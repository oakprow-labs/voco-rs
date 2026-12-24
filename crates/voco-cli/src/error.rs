use std::fmt;

/// Why the program did not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CliError {
    /// The command line is wrong. The text says how.
    Usage(String),
    /// The command line is fine, but the run failed. The text says why.
    Failed(String),
}

impl CliError {
    /// The exit code of the program: 2 for [`CliError::Usage`] and 1 for [`CliError::Failed`].
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Failed(_) => 1,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Usage(text) | Self::Failed(text)) = self;
        f.write_str(text)
    }
}

impl std::error::Error for CliError {}
