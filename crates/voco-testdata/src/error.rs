use std::fmt;

/// What can go wrong while reading a manifest, synthesizing a clip, or loading
/// and fetching test data.
///
/// The enum is `#[non_exhaustive]`: match it with a wildcard arm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The manifest text is not valid TOML, uses an unsupported schema, or
    /// breaks one of its rules (duplicate ids, a blank field, a malformed
    /// checksum or revision, and so on).
    InvalidManifest {
        /// What was wrong.
        reason: String,
    },
    /// A clip path that is empty or has an empty, `.` or `..` component, or a
    /// backslash, colon or NUL. It holds the path.
    InvalidPath(String),
    /// A dataset's licence is not in the [`LicenseAllowList`](crate::LicenseAllowList), so none of its
    /// clips are fetched or read.
    LicenseNotAllowed {
        /// The id of the dataset.
        dataset: String,
        /// The dataset's licence identifier, as the manifest gives it.
        license: String,
    },
    /// No clip has this id in the manifest.
    UnknownClip(String),
    /// Fetched bytes do not match the clip's SHA-256 in the manifest. The bytes
    /// are not stored.
    ChecksumMismatch {
        /// The id of the clip.
        clip: String,
        /// The SHA-256 the manifest lists, in lowercase hex.
        expected: String,
        /// The SHA-256 of the fetched bytes, in lowercase hex.
        actual: String,
    },
    /// A WAV file could not be decoded, or a loaded clip's sample rate differs
    /// from the manifest's. The text says why.
    InvalidWav(String),
    /// A FLAC stream could not be decoded, is not 16-bit mono, or holds a
    /// different number of samples than its stream info states.
    InvalidFlac(String),
    /// A [`SynthSpec`](crate::SynthSpec) is out of range: a zero sample rate,
    /// a noise amplitude outside `0.0..=1.0`, or a speech range that does not
    /// satisfy `start < end <= total`.
    InvalidSynth(String),
    /// Getting a clip's bytes failed: the clip is not cached and the fetcher is
    /// offline, or the network, server, redirect, size or archive rules refused it.
    Fetch(String),
    /// A file-system or runtime error, as the text of the underlying
    /// [`std::io::Error`].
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
