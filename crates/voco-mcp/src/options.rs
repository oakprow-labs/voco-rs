use std::fmt;

/// Settings for an [`McpServer`](crate::McpServer). Start from
/// [`ServerOptions::default`] and change fields with the setters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ServerOptions {
    /// How many sessions may be live at once; a cancelled session no longer
    /// counts. `start_session` fails with `session_limit` at the limit.
    /// Default 8.
    pub max_sessions: usize,
    /// Whether each synthesised audio frame holds its turn for the frame's
    /// duration, standing in for a speaker, so that a cancel can stop audio
    /// that has not played yet. With `false` the frames are recorded as fast
    /// as the backend produces them. Default `true`.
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
    /// Sets [`max_sessions`](ServerOptions::max_sessions).
    pub fn max_sessions(mut self, value: usize) -> Self {
        self.max_sessions = value;
        self
    }

    /// Sets [`realtime_playback`](ServerOptions::realtime_playback).
    pub fn realtime_playback(mut self, value: bool) -> Self {
        self.realtime_playback = value;
        self
    }
}

/// Why an [`McpServer`](crate::McpServer) could not be made or stopped
/// abnormally.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServeError {
    /// The backends cannot do what a voice session needs: the `Mid` must take
    /// and emit text, and the `Tts` must take text and emit audio. The text
    /// says which. Returned by [`McpServer::new`](crate::McpServer::new).
    Unsupported(String),
    /// The MCP connection failed, for example the client's initialize
    /// handshake did not complete or the transport broke. The text is the
    /// transport's own description. Returned by
    /// [`McpServer::serve`](crate::McpServer::serve).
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
