//! Out-of-process adapter for voco-rs backends.
//!
//! An STT, Mid or TTS backend runs as a child process and speaks the provisional
//! adapter wire format over its stdin and stdout: JSON lines led by `v`, the
//! event lines of `voco-wire`, and audio as raw little-endian `f32` samples
//! after the line that announces them. [`AdapterStt`], [`AdapterMid`] and
//! [`AdapterTts`] implement the `voco-core` traits over it. The format is described in
//! `docs/api-m9a.md`. [`WebSocketLaunch`] carries the same messages over a
//! WebSocket instead.

mod hidden;
mod host;
mod launch;
mod options;
mod run;
mod stages;
mod websocket;
mod wire;

pub use host::{HostOptions, WebSocketHost};
pub use launch::{Channel, ChildCommand, Launch};
pub use options::AdapterOptions;
pub use stages::{AdapterMid, AdapterStt, AdapterTts};
pub use websocket::WebSocketLaunch;
