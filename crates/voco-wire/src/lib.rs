//! Versioned JSON wire format for voco-rs events.
//!
//! Each event is one JSON object on one line, led by the field `v`. Audio is
//! not inlined: an event that carries samples refers to them by `id`, and the
//! samples travel separately as binary.

mod encode;
mod log;

pub use encode::{Encoded, Encoder, WireError, WireKind};
pub use log::{WireLog, conversation_log};

/// The version written to the `v` field of every line.
pub const WIRE_VERSION: u32 = 1;

/// The longest line, in bytes and without its newline, that a reader of the
/// format must accept. [`Encoder::encode`] refuses an event whose line would
/// be longer. The limit counts the bytes before the newline; a line of exactly
/// `MAX_LINE_BYTES` bytes is accepted.
pub const MAX_LINE_BYTES: usize = 1 << 20;
