//! An MCP server exposing voco-rs voice sessions as tools.
//!
//! [`McpServer`] speaks the Model Context Protocol over any pair of async
//! byte streams, such as a process's stdin and stdout, and offers four tools:
//! `start_session`, `send_text`, `stream_events` and `cancel`. A session runs
//! one turn at a time through a `Mid` (text in, text out) and a `Tts` (text in,
//! audio out) from `voco-core`; its events are recorded and read back with a
//! cursor. [`ServerOptions`] sets the session limit and the playback pacing,
//! and [`ServeError`] is the error of making and serving. The tools are
//! described in `docs/api-m5a.md`.

mod options;
mod server;
mod session;

pub use options::{ServeError, ServerOptions};
pub use server::McpServer;
