//! AG-UI events mapped from the voco-rs event bus.

mod event;
mod mapper;

pub use event::{AguiEvent, CustomEvent, Playback, RunOutcome, TextRole, TokenUsage, Transcript};
pub use mapper::AguiMapper;
