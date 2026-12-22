use std::fmt;

/// Why an [`Aec`](crate::Aec) or a [`Reframer`](crate::Reframer) refused a
/// call or a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AecError {
    /// A frame did not have the length the canceller works in.
    InvalidFrameLength {
        /// The frame length the canceller expects, in samples.
        expected: usize,
        /// The length of the slice that was passed, in samples.
        got: usize,
    },
    /// A constructor was given a value it cannot use, such as a zero frame
    /// length. The text says which.
    InvalidConfig(String),
    /// The echo cancellation backend failed or refused a frame. The text is
    /// the backend's own description.
    Backend(String),
}

impl fmt::Display for AecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFrameLength { expected, got } => {
                write!(f, "frame has {got} samples, expected {expected}")
            }
            Self::InvalidConfig(reason) => write!(f, "invalid configuration: {reason}"),
            Self::Backend(reason) => write!(f, "backend error: {reason}"),
        }
    }
}

impl std::error::Error for AecError {}
