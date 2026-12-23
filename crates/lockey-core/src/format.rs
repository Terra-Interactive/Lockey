//! On-disk layout of a `.lockey` file. See FORMAT.md at the repository root.
//!
//! ```text
//! magic "LOCKEY" (6) | version u16 LE | params_len u32 LE | params JSON
//!                    | slots_len u32 LE | slots JSON | encrypted stream ...
//! ```
//!
//! `params` never changes after creation and is authenticated as AAD by every
//! stream chunk and every key slot. `slots` may be rewritten (new password,
//! recovery key, Windows Hello) without re-encrypting the payload.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

pub const MAGIC: &[u8; 6] = b"LOCKEY";
pub const FORMAT_VERSION: u16 = 1;
pub const EXTENSION: &str = "lockey";

pub const CIPHER_ID: &str = "xchacha20poly1305-stream-be32";
pub const COMPRESSION_ID: &str = "zstd";
pub const PAYLOAD_ID: &str = "tar";

/// XChaCha20 nonce (24) minus the 5 bytes the STREAM-BE32 construction uses
/// for its counter and last-chunk flag.
pub const STREAM_NONCE_LEN: usize = 19;
pub const TAG_LEN: usize = 16;
pub const DEFAULT_CHUNK_SIZE: u32 = 64 * 1024;
pub const MIN_CHUNK_SIZE: u32 = 1024;
pub const MAX_CHUNK_SIZE: u32 = 16 * 1024 * 1024;

const MAX_SECTION_LEN: u32 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Params {
    pub cipher: String,
    pub chunk_size: u32,
    #[serde(with = "b64")]
    pub stream_nonce: Vec<u8>,
    pub compression: String,
    pub payload: String,
}

impl Params {
    pub fn new(chunk_size: u32, stream_nonce: Vec<u8>) -> Self {
        Self {
            cipher: CIPHER_ID.into(),
            chunk_size,
            stream_nonce,
            compression: COMPRESSION_ID.into(),
            payload: PAYLOAD_ID.into(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.cipher != CIPHER_ID {
            return Err(Error::Malformed(format!("unknown cipher {:?}", self.cipher)));
        }
        if self.compression != COMPRESSION_ID {
            return Err(Error::Malformed(format!("unknown compression {:?}", self.compression)));
        }
        if self.payload != PAYLOAD_ID {
            return Err(Error::Malformed(format!("unknown payload {:?}", self.payload)));
        }
        if self.stream_nonce.len() != STREAM_NONCE_LEN {
            return Err(Error::Malformed("bad stream nonce length".into()));
        }
        if !(MIN_CHUNK_SIZE..=MAX_CHUNK_SIZE).contains(&self.chunk_size) {
            return Err(Error::Malformed(format!("chunk size {} out of range", self.chunk_size)));
        }
        Ok(())
    }
}

/// A key slot holds the file's master key, wrapped by one way of unlocking it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Slot {
    Password {
        kdf: Kdf,
        #[serde(with = "b64")]
        nonce: Vec<u8>,
        #[serde(with = "b64")]
        wrapped_key: Vec<u8>,
    },
    /// A slot kind written by a newer Lockey (e.g. Windows Hello). Skipped.
    #[serde(other)]
    Unknown,
}

impl Slot {
    pub fn kind(&self) -> &'static str {
        match self {
            Slot::Password { .. } => "password",
            Slot::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "alg", rename_all = "snake_case")]
pub enum Kdf {
    Argon2id {
        m_cost_kib: u32,
        t_cost: u32,
        p_cost: u32,
        #[serde(with = "b64")]
        salt: Vec<u8>,
    },
}

#[derive(Debug, Clone)]
pub struct Header {
    pub version: u16,
    pub params: Params,
    /// The exact params bytes from the file; these, not a re-serialisation,
    /// are what the AAD covers.
    pub params_bytes: Vec<u8>,
    pub slots: Vec<Slot>,
}

impl Header {
    pub fn aad(&self) -> Vec<u8> {
        aad(&self.params_bytes)
    }
}

/// Additional authenticated data: everything in the file up to and including
/// the params section.
pub fn aad(params_bytes: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(MAGIC.len() + 6 + params_bytes.len());
    v.extend_from_slice(MAGIC);
    v.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    v.extend_from_slice(&(params_bytes.len() as u32).to_le_bytes());
    v.extend_from_slice(params_bytes);
    v
}

pub fn encode_params(params: &Params) -> Result<Vec<u8>> {
    serde_json::to_vec(params).map_err(|e| Error::Internal(e.to_string()))
}

pub fn write_header<W: Write>(w: &mut W, params_bytes: &[u8], slots: &[Slot]) -> Result<()> {
    let slots_bytes = serde_json::to_vec(slots).map_err(|e| Error::Internal(e.to_string()))?;
    w.write_all(MAGIC)?;
    w.write_all(&FORMAT_VERSION.to_le_bytes())?;
    write_section(w, params_bytes)?;
    write_section(w, &slots_bytes)?;
    Ok(())
}

pub fn read_header<R: Read>(r: &mut R) -> Result<Header> {
    let mut magic = [0u8; 6];
    r.read_exact(&mut magic).map_err(|_| Error::NotLockey)?;
    if &magic != MAGIC {
        return Err(Error::NotLockey);
    }

    let mut ver = [0u8; 2];
    r.read_exact(&mut ver).map_err(truncated)?;
    let version = u16::from_le_bytes(ver);
    if version != FORMAT_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }

    let params_bytes = read_section(r)?;
    let params: Params = serde_json::from_slice(&params_bytes)
        .map_err(|e| Error::Malformed(format!("params: {e}")))?;
    params.validate()?;

    let slots_bytes = read_section(r)?;
    let slots: Vec<Slot> = serde_json::from_slice(&slots_bytes)
        .map_err(|e| Error::Malformed(format!("key slots: {e}")))?;

    Ok(Header { version, params, params_bytes, slots })
}

fn write_section<W: Write>(w: &mut W, bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len())
        .ok()
        .filter(|&l| l <= MAX_SECTION_LEN)
        .ok_or_else(|| io::Error::other("header section too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(bytes)
}

fn read_section<R: Read>(r: &mut R) -> Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).map_err(truncated)?;
    let len = u32::from_le_bytes(len);
    if len > MAX_SECTION_LEN {
        return Err(Error::Malformed("header section too large".into()));
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf).map_err(truncated)?;
    Ok(buf)
}

fn truncated(e: io::Error) -> Error {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        Error::Malformed("header is truncated".into())
    } else {
        Error::Io(e)
    }
}

mod b64 {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        STANDARD.decode(s).map_err(serde::de::Error::custom)
    }
}
