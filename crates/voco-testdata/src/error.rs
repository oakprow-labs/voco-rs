use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    InvalidManifest {
        reason: String,
    },
    InvalidPath(String),
    LicenseNotAllowed {
        dataset: String,
        license: String,
    },
    UnknownClip(String),
    ChecksumMismatch {
        clip: String,
        expected: String,
        actual: String,
    },
    InvalidWav(String),
    Fetch(String),
    Io(String),
    NotImplemented,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}
