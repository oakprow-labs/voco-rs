use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ServerOptions {
    pub max_sessions: usize,
    pub realtime_playback: bool,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            max_sessions: 8,
            realtime_playback: true,
        }
    }
}

impl ServerOptions {
    pub fn max_sessions(mut self, value: usize) -> Self {
        self.max_sessions = value;
        self
    }

    pub fn realtime_playback(mut self, value: bool) -> Self {
        self.realtime_playback = value;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServeError {
    Unsupported(String),
    Transport(String),
}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(reason) => write!(f, "unsupported backend: {reason}"),
            Self::Transport(reason) => write!(f, "transport failed: {reason}"),
        }
    }
}

impl std::error::Error for ServeError {}
