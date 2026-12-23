use std::{fmt, io, path::PathBuf};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this is not a .lockey file")]
    NotLockey,

    #[error("this .lockey file uses format version {0}, which this build of Lockey doesn't understand")]
    UnsupportedVersion(u16),

    #[error("malformed .lockey file: {0}")]
    Malformed(String),

    #[error("wrong password")]
    WrongPassword,

    #[error("the data is corrupted or has been tampered with")]
    Tampered,

    #[error("{} already exists", .0.display())]
    AlreadyExists(PathBuf),

    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),

    #[error("{0}")]
    InvalidInput(String),

    #[error("internal error: {0}")]
    Internal(String),

    #[error(transparent)]
    Io(io::Error),
}

/// Marker carried inside `io::Error` when authenticated decryption fails, so it
/// can travel through zstd/tar and be recognised again on the way out.
#[derive(Debug)]
pub(crate) struct TamperedData;

impl fmt::Display for TamperedData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("authentication failed: data is corrupted or tampered with")
    }
}

impl std::error::Error for TamperedData {}

pub(crate) fn tampered() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, TamperedData)
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        if carries_tamper_marker(&e) {
            Error::Tampered
        } else {
            Error::Io(e)
        }
    }
}

/// tar and zstd wrap the errors of the reader beneath them, so walk the whole
/// chain. `io::Error::source()` skips its own payload, hence the `get_ref`.
fn carries_tamper_marker(e: &io::Error) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if err.is::<TamperedData>() {
            return true;
        }
        if let Some(ioe) = err.downcast_ref::<io::Error>()
            && let Some(inner) = ioe.get_ref()
            && inner.is::<TamperedData>()
        {
            return true;
        }
        cur = err.source();
    }
    false
}
