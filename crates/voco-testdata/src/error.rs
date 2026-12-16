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
    InvalidFlac(String),
    InvalidSynth(String),
    Fetch(String),
    Io(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidManifest { reason } => write!(f, "invalid manifest: {reason}"),
            Self::InvalidPath(path) => write!(f, "invalid clip path {path:?}"),
            Self::LicenseNotAllowed { dataset, license } => {
                write!(
                    f,
                    "dataset {dataset} has licence {license:?}, which is not allowed"
                )
            }
            Self::UnknownClip(clip) => write!(f, "unknown clip {clip:?}"),
            Self::ChecksumMismatch {
                clip,
                expected,
                actual,
            } => write!(f, "clip {clip}: expected sha256 {expected}, got {actual}"),
            Self::InvalidWav(reason) => write!(f, "invalid wav: {reason}"),
            Self::InvalidFlac(reason) => write!(f, "invalid flac: {reason}"),
            Self::InvalidSynth(reason) => write!(f, "invalid synthetic clip spec: {reason}"),
            Self::Fetch(reason) => write!(f, "fetch failed: {reason}"),
            Self::Io(reason) => write!(f, "i/o error: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}
