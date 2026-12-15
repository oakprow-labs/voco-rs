//! Versioned JSON wire format for voco-rs events.
//!
//! Each event is one JSON object on one line, led by the field `v`. Audio is
//! not inlined: an event that carries samples refers to them by `id`, and the
//! samples travel separately as binary.

mod encode;
mod log;

pub use encode::{Encoded, Encoder, WireError, WireKind};
pub use log::{WireLog, conversation_log};

pub const WIRE_VERSION: u32 = 1;
