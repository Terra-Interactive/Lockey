//! Key handling and the chunked authenticated stream.

use std::io::{self, Read, Write};

use argon2::{Algorithm, Argon2, Params as ArgonParams, Version};
use chacha20poly1305::{
    Key, KeyInit, XChaCha20Poly1305, XNonce,
    aead::{
        Aead, Payload,
        generic_array::GenericArray,
        stream::{DecryptorBE32, EncryptorBE32},
    },
};
use zeroize::{Zeroize, Zeroizing};

use crate::{
    error::{Error, Result, tampered},
    format::{Kdf, STREAM_NONCE_LEN, Slot, TAG_LEN},
};

pub const KEY_LEN: usize = 32;
const WRAP_NONCE_LEN: usize = 24;
const SALT_LEN: usize = 16;

// Upper bounds accepted when *reading* a file, so a hostile header can't make
// us allocate 100 GiB or spin for an hour before saying "wrong password".
const MAX_M_COST_KIB: u32 = 4 * 1024 * 1024;
const MAX_T_COST: u32 = 64;
const MAX_P_COST: u32 = 64;

pub type MasterKey = Zeroizing<[u8; KEY_LEN]>;

/// Argon2id cost for new password slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfCost {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfCost {
    /// 64 MiB, 3 passes, 4 lanes: well under a second on a modern PC, and
    /// expensive enough to make offline guessing slow.
    fn default() -> Self {
        Self { m_cost_kib: 64 * 1024, t_cost: 3, p_cost: 4 }
    }
}

pub fn random_array<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Internal(format!("OS random generator failed: {e}")))?;
    Ok(b)
}

pub fn new_master_key() -> Result<MasterKey> {
    Ok(Zeroizing::new(random_array::<KEY_LEN>()?))
}

fn derive_kek(password: &[u8], kdf: &Kdf) -> Result<Zeroizing<[u8; KEY_LEN]>> {
    match kdf {
        Kdf::Argon2id { m_cost_kib, t_cost, p_cost, salt } => {
            if *m_cost_kib > MAX_M_COST_KIB || *t_cost > MAX_T_COST || *p_cost > MAX_P_COST {
                return Err(Error::Malformed("unreasonable key-derivation settings".into()));
            }
            let params = ArgonParams::new(*m_cost_kib, *t_cost, *p_cost, Some(KEY_LEN))
                .map_err(|e| Error::Malformed(format!("key-derivation settings: {e}")))?;
            let mut out = Zeroizing::new([0u8; KEY_LEN]);
            Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
                .hash_password_into(password, salt, &mut out[..])
                .map_err(|e| Error::Malformed(format!("key derivation: {e}")))?;
            Ok(out)
        }
    }
}

pub fn new_password_slot(password: &[u8], master: &[u8; KEY_LEN], aad: &[u8], cost: &KdfCost) -> Result<Slot> {
    let kdf = Kdf::Argon2id {
        m_cost_kib: cost.m_cost_kib,
        t_cost: cost.t_cost,
        p_cost: cost.p_cost,
        salt: random_array::<SALT_LEN>()?.to_vec(),
    };
    let kek = derive_kek(password, &kdf)?;
    let nonce = random_array::<WRAP_NONCE_LEN>()?;
    let wrapped_key = XChaCha20Poly1305::new(Key::from_slice(&kek[..]))
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: &master[..], aad })
        .map_err(|_| Error::Internal("failed to wrap master key".into()))?;
    Ok(Slot::Password { kdf, nonce: nonce.to_vec(), wrapped_key })
}

/// Returns `Error::WrongPassword` if the slot isn't a password slot or the
/// password doesn't open it.
pub fn open_password_slot(slot: &Slot, password: &[u8], aad: &[u8]) -> Result<MasterKey> {
    let Slot::Password { kdf, nonce, wrapped_key } = slot else {
        return Err(Error::WrongPassword);
    };
    if nonce.len() != WRAP_NONCE_LEN {
        return Err(Error::Malformed("bad key-slot nonce length".into()));
    }
    let kek = derive_kek(password, kdf)?;
    let plain = Zeroizing::new(
        XChaCha20Poly1305::new(Key::from_slice(&kek[..]))
            .decrypt(XNonce::from_slice(nonce), Payload { msg: wrapped_key, aad })
            .map_err(|_| Error::WrongPassword)?,
    );
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    if plain.len() != KEY_LEN {
        return Err(Error::Malformed("bad master key length".into()));
    }
    key.copy_from_slice(&plain);
    Ok(key)
}

fn stream_cipher(key: &[u8; KEY_LEN], nonce: &[u8]) -> (XChaCha20Poly1305, [u8; STREAM_NONCE_LEN]) {
    let mut n = [0u8; STREAM_NONCE_LEN];
    n.copy_from_slice(nonce);
    (XChaCha20Poly1305::new(Key::from_slice(key)), n)
}

/// Encrypts everything written to it in fixed-size chunks (STREAM-BE32).
/// Every chunk except the last holds exactly `chunk` plaintext bytes; the
/// last holds fewer (possibly zero) and is flagged as last, so truncation and
/// reordering are detected. Call [`EncryptWriter::finish`] or the output is
/// unreadable.
pub struct EncryptWriter<W: Write> {
    inner: W,
    enc: Option<EncryptorBE32<XChaCha20Poly1305>>,
    buf: Zeroizing<Vec<u8>>,
    chunk: usize,
    aad: Vec<u8>,
}

impl<W: Write> EncryptWriter<W> {
    /// `nonce` must be [`STREAM_NONCE_LEN`] bytes.
    pub fn new(inner: W, key: &[u8; KEY_LEN], nonce: &[u8], chunk: usize, aad: Vec<u8>) -> Self {
        let (cipher, n) = stream_cipher(key, nonce);
        Self {
            inner,
            enc: Some(EncryptorBE32::from_aead(cipher, GenericArray::from_slice(&n))),
            buf: Zeroizing::new(Vec::with_capacity(chunk)),
            chunk,
            aad,
        }
    }

    fn flush_chunk(&mut self) -> io::Result<()> {
        let enc = self.enc.as_mut().ok_or_else(|| io::Error::other("stream already finished"))?;
        let ct = enc
            .encrypt_next(Payload { msg: self.buf.as_slice(), aad: &self.aad })
            .map_err(|_| io::Error::other("encryption failed"))?;
        self.inner.write_all(&ct)?;
        self.buf.zeroize();
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        if self.buf.len() == self.chunk {
            self.flush_chunk()?;
        }
        let enc = self.enc.take().ok_or_else(|| io::Error::other("stream already finished"))?;
        let ct = enc
            .encrypt_last(Payload { msg: self.buf.as_slice(), aad: &self.aad })
            .map_err(|_| io::Error::other("encryption failed"))?;
        self.inner.write_all(&ct)?;
        self.inner.flush()?;
        Ok(self.inner)
    }
}

impl<W: Write> Write for EncryptWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.buf.len() == self.chunk {
            self.flush_chunk()?;
        }
        let n = (self.chunk - self.buf.len()).min(data.len());
        self.buf.extend_from_slice(&data[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        // A partial chunk can't be emitted early; it is written on finish().
        self.inner.flush()
    }
}

/// Reverse of [`EncryptWriter`]. Any authentication failure, truncation or
/// trailing garbage surfaces as an `InvalidData` error that converts to
/// [`Error::Tampered`].
pub struct DecryptReader<R: Read> {
    inner: R,
    dec: Option<DecryptorBE32<XChaCha20Poly1305>>,
    ct: Vec<u8>,
    out: Zeroizing<Vec<u8>>,
    pos: usize,
    chunk: usize,
    aad: Vec<u8>,
    finished: bool,
}

impl<R: Read> DecryptReader<R> {
    pub fn new(inner: R, key: &[u8; KEY_LEN], nonce: &[u8], chunk: usize, aad: Vec<u8>) -> Self {
        let (cipher, n) = stream_cipher(key, nonce);
        Self {
            inner,
            dec: Some(DecryptorBE32::from_aead(cipher, GenericArray::from_slice(&n))),
            ct: Vec::with_capacity(chunk + TAG_LEN),
            out: Zeroizing::new(Vec::new()),
            pos: 0,
            chunk,
            aad,
            finished: false,
        }
    }

    /// True once the final chunk has been verified and the input is at EOF.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        let want = self.chunk + TAG_LEN;
        self.ct.resize(want, 0);
        let got = read_full(&mut self.inner, &mut self.ct)?;
        let plain = if got == want {
            let dec = self.dec.as_mut().ok_or_else(tampered)?;
            dec.decrypt_next(Payload { msg: &self.ct[..], aad: &self.aad })
                .map_err(|_| tampered())?
        } else {
            let dec = self.dec.take().ok_or_else(tampered)?;
            let plain = dec
                .decrypt_last(Payload { msg: &self.ct[..got], aad: &self.aad })
                .map_err(|_| tampered())?;
            let mut probe = [0u8; 1];
            if read_full(&mut self.inner, &mut probe)? != 0 {
                return Err(tampered());
            }
            self.finished = true;
            plain
        };
        self.out = Zeroizing::new(plain);
        self.pos = 0;
        Ok(())
    }
}

impl<R: Read> Read for DecryptReader<R> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.out.len() {
            if self.finished {
                return Ok(0);
            }
            self.next_chunk()?;
        }
        let n = dst.len().min(self.out.len() - self.pos);
        dst[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHUNK: usize = 1024;

    fn roundtrip(len: usize) -> Vec<u8> {
        let key = [7u8; KEY_LEN];
        let nonce = [9u8; STREAM_NONCE_LEN];
        let data: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();

        let mut w = EncryptWriter::new(Vec::new(), &key, &nonce, CHUNK, b"aad".to_vec());
        w.write_all(&data).unwrap();
        let ct = w.finish().unwrap();

        let mut r = DecryptReader::new(&ct[..], &key, &nonce, CHUNK, b"aad".to_vec());
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert!(r.is_finished());
        assert_eq!(out, data, "len {len}");
        ct
    }

    #[test]
    fn stream_roundtrips_at_chunk_boundaries() {
        for len in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK, 5000] {
            roundtrip(len);
        }
    }

    #[test]
    fn stream_rejects_flipped_bit_truncation_and_wrong_aad() {
        let key = [7u8; KEY_LEN];
        let nonce = [9u8; STREAM_NONCE_LEN];
        let ct = roundtrip(3 * CHUNK);

        let read = |bytes: &[u8], aad: &[u8]| {
            let mut r = DecryptReader::new(bytes, &key, &nonce, CHUNK, aad.to_vec());
            let mut out = Vec::new();
            r.read_to_end(&mut out)
        };

        let mut flipped = ct.clone();
        flipped[10] ^= 1;
        assert!(read(&flipped, b"aad").is_err());

        // Dropping the final (empty) chunk leaves a stream that ends on a
        // full "next" chunk: must not be accepted as complete.
        assert!(read(&ct[..3 * (CHUNK + TAG_LEN)], b"aad").is_err());
        assert!(read(&ct[..ct.len() - 1], b"aad").is_err());

        let mut extra = ct.clone();
        extra.push(0);
        assert!(read(&extra, b"aad").is_err());

        assert!(read(&ct, b"other").is_err());
    }
}
