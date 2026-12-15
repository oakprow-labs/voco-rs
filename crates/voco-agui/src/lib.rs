//! AG-UI events mapped from the voco-rs event bus.

mod event;
mod mapper;

pub use event::{AguiEvent, RunOutcome, TextRole, TokenUsage};
pub use mapper::AguiMapper;
