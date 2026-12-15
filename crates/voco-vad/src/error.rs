use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VadError {
    InvalidFrameLength { expected: usize, got: usize },
    UnsupportedSampleRate(u32),
    InvalidConfig(String),
    Backend(String),
}

impl fmt::Display for VadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFrameLength { expected, got } => {
                write!(f, "frame has {got} samples, expected {expected}")
            }
            Self::UnsupportedSampleRate(rate) => write!(f, "unsupported sample rate {rate} Hz"),
            Self::InvalidConfig(reason) => write!(f, "invalid configuration: {reason}"),
            Self::Backend(reason) => write!(f, "backend error: {reason}"),
        }
    }
}

impl std::error::Error for VadError {}
