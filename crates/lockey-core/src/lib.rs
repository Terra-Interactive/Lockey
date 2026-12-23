//! Lockey's container format and the operations on it.
//!
//! A folder is packed with tar, compressed with zstd and encrypted with a
//! random master key. The master key is stored wrapped in one or more key
//! slots (today: password via Argon2id). See FORMAT.md.

pub mod crypto;
pub mod error;
pub mod format;

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter},
    path::{Path, PathBuf},
};

pub use crypto::KdfCost;
pub use error::{Error, Result};
pub use format::{EXTENSION, Header};

use crypto::{DecryptReader, EncryptWriter, MasterKey, random_array};
use format::{Params, STREAM_NONCE_LEN, Slot};

#[derive(Debug, Clone)]
pub struct SealOptions {
    pub chunk_size: u32,
    pub kdf: KdfCost,
    pub zstd_level: i32,
}

impl Default for SealOptions {
    fn default() -> Self {
        Self { chunk_size: format::DEFAULT_CHUNK_SIZE, kdf: KdfCost::default(), zstd_level: 3 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryInfo {
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
}

/// `C:\stuff\Photos` -> `C:\stuff\Photos.lockey`
pub fn default_sealed_path(folder: &Path) -> io::Result<PathBuf> {
    let folder = std::path::absolute(folder)?;
    let mut name = folder.file_name().map(OsString::from).unwrap_or_default();
    name.push(".");
    name.push(EXTENSION);
    Ok(folder.with_file_name(name))
}

/// Packs `src` into a new `.lockey` file at `dest`. The original folder is
/// left untouched. Writes to `<dest>.part` first and renames on success, so a
/// crash never leaves a half-written file under the real name.
pub fn seal_folder(src: &Path, dest: &Path, password: &[u8], opts: &SealOptions) -> Result<()> {
    let src = std::path::absolute(src)?;
    let dest = std::path::absolute(dest)?;
    if !src.is_dir() {
        return Err(Error::NotAFolder(src));
    }
    if dest.starts_with(&src) {
        return Err(Error::InvalidInput("the .lockey file can't be saved inside the folder it locks".into()));
    }
    if dest.exists() {
        return Err(Error::AlreadyExists(dest));
    }
    let name = src
        .file_name()
        .ok_or_else(|| Error::InvalidInput("a whole drive can't be locked, pick a folder".into()))?
        .to_owned();
    if !(format::MIN_CHUNK_SIZE..=format::MAX_CHUNK_SIZE).contains(&opts.chunk_size) {
        return Err(Error::InvalidInput("chunk size out of range".into()));
    }

    let master = crypto::new_master_key()?;
    let stream_nonce = random_array::<STREAM_NONCE_LEN>()?;
    let params_bytes = format::encode_params(&Params::new(opts.chunk_size, stream_nonce.to_vec()))?;
    let aad = format::aad(&params_bytes);
    let slot = crypto::new_password_slot(password, &master, &aad, &opts.kdf)?;

    let mut part = dest.clone().into_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    let file = OpenOptions::new().write(true).create_new(true).open(&part)?;

    let written = (|| -> Result<()> {
        let mut w = BufWriter::new(file);
        format::write_header(&mut w, &params_bytes, &[slot])?;
        let enc = EncryptWriter::new(w, &master, &stream_nonce, opts.chunk_size as usize, aad);
        let zstd = zstd::stream::write::Encoder::new(enc, opts.zstd_level)?;
        let mut tar = tar::Builder::new(zstd);
        tar.follow_symlinks(false);
        tar.append_dir_all(&name, &src)?;
        let enc = tar.into_inner()?.finish()?;
        let file = enc.finish()?.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(())
    })();

    match written {
        Ok(()) => {
            fs::rename(&part, &dest)?;
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Reads the plaintext header. No password needed; reveals no file names.
pub fn read_info(path: &Path) -> Result<Header> {
    format::read_header(&mut BufReader::new(File::open(path)?))
}

/// Lists the contents. Decrypts and authenticates the whole file, so a
/// successful listing also proves the file is intact.
pub fn inspect(path: &Path, password: &[u8]) -> Result<Vec<EntryInfo>> {
    let mut archive = open_payload(path, password)?;
    let mut list = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        list.push(EntryInfo {
            path: entry.path()?.into_owned(),
            size: entry.size(),
            is_dir: entry.header().entry_type().is_dir(),
        });
        io::copy(&mut entry, &mut io::sink())?;
    }
    drain(archive)?;
    Ok(list)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// Where the folder landed.
    pub path: PathBuf,
    /// True if a folder with the original name was already there, so this one
    /// got a " (2)", " (3)", ... suffix.
    pub renamed: bool,
}

/// Restores the folder into `out_parent`. Never overwrites: on a name clash
/// the restored folder gets a numbered suffix (see [`Restored::renamed`]).
/// The `.lockey` file is left untouched; deleting it is the caller's call.
///
/// Extraction goes to a staging folder first and is only moved into place
/// once the whole file has authenticated, so tampered data never shows up
/// half-restored.
pub fn unseal(path: &Path, password: &[u8], out_parent: &Path) -> Result<Restored> {
    let mut archive = open_payload(path, password)?;
    fs::create_dir_all(out_parent)?;
    let staging = out_parent.join(format!(".lockey-staging-{}", hex(&random_array::<8>()?)));
    fs::create_dir(&staging)?;

    let restored = (|| -> Result<Restored> {
        archive.set_preserve_mtime(true);
        archive.unpack(&staging)?;
        drain(archive)?;

        let mut top = fs::read_dir(&staging)?.collect::<io::Result<Vec<_>>>()?;
        if top.len() != 1 || !top[0].file_type()?.is_dir() {
            return Err(Error::Malformed("expected exactly one top-level folder".into()));
        }
        let name = top.remove(0).file_name();
        let target = free_name(out_parent, &name);
        fs::rename(staging.join(&name), &target)?;
        Ok(Restored { renamed: target.file_name() != Some(name.as_os_str()), path: target })
    })();

    let _ = fs::remove_dir_all(&staging);
    restored
}

type PayloadReader = zstd::stream::read::Decoder<'static, BufReader<DecryptReader<BufReader<File>>>>;

fn open_payload(path: &Path, password: &[u8]) -> Result<tar::Archive<PayloadReader>> {
    let mut r = BufReader::new(File::open(path)?);
    let header = format::read_header(&mut r)?;
    let aad = header.aad();
    let master = unlock_master(&header, password, &aad)?;
    let p = &header.params;
    let dec = DecryptReader::new(r, &master, &p.stream_nonce, p.chunk_size as usize, aad);
    Ok(tar::Archive::new(zstd::stream::read::Decoder::new(dec)?))
}

fn unlock_master(header: &Header, password: &[u8], aad: &[u8]) -> Result<MasterKey> {
    for slot in header.slots.iter().filter(|s| matches!(s, Slot::Password { .. })) {
        match crypto::open_password_slot(slot, password, aad) {
            Err(Error::WrongPassword) => continue,
            other => return other,
        }
    }
    Err(Error::WrongPassword)
}

/// tar stops at its end-of-archive marker; keep reading so the final stream
/// chunk is authenticated too. Without this, a cut-off file could pass.
fn drain(archive: tar::Archive<PayloadReader>) -> Result<()> {
    let mut zstd = archive.into_inner();
    io::copy(&mut zstd, &mut io::sink())?;
    if !zstd.finish().into_inner().is_finished() {
        return Err(Error::Tampered);
    }
    Ok(())
}

fn free_name(parent: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| {
            let mut s = name.to_owned();
            s.push(format!(" ({n})"));
            parent.join(s)
        })
        .find(|p| !p.exists())
        .expect("unbounded range")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
