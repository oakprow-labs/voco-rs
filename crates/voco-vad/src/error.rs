use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
/// Errors from voice activity detection and endpointing.
pub enum VadError {
    /// A frame did not have the length the backend requires.
    InvalidFrameLength {
        /// The frame length the backend requires, in samples.
        expected: usize,
        /// The length of the frame that was passed, in samples.
        got: usize,
    },
    /// A frame held a NaN or infinite sample; `index` is the first such sample.
    NonFiniteSample {
        /// The position of the first non-finite sample in the frame.
        index: usize,
    },
    /// The backend does not support the requested sample rate (in hertz).
    UnsupportedSampleRate(u32),
    /// A configuration value was rejected; the text says which and why.
    InvalidConfig(String),
    /// The backend failed; the text is its own description.
    Backend(String),
}

impl fmt::Display for VadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFrameLength { expected, got } => {
                write!(f, "frame has {got} samples, expected {expected}")
            }
            Self::NonFiniteSample { index } => write!(f, "sample {index} is not finite"),
            Self::UnsupportedSampleRate(rate) => write!(f, "unsupported sample rate {rate} Hz"),
            Self::InvalidConfig(reason) => write!(f, "invalid configuration: {reason}"),
            Self::Backend(reason) => write!(f, "backend error: {reason}"),
        }
    }
}

impl std::error::Error for VadError {}
