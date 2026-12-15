//! Core types and traits of the voco-rs voice pipeline.

mod duplex;
mod fakes;
mod harness;
mod history;
mod overlap;
mod turns;
mod types;

pub use duplex::{Conversation, ConversationStep};
pub use fakes::{EchoMid, LoopbackAudioMid, ScriptedStt, ScriptedTts};
pub use harness::{ConversationReport, Stage, run_conversation};
pub use history::{HeardTextTracker, History, HistoryEntry, PlayedUpTo, Role};
pub use overlap::{OverlapClass, OverlapClassifier, OverlapConfig, OverlapCounts, OverlapInput};
pub use turns::{EventBus, TurnAction, TurnGate, TurnManager, TurnSignal, TurnState};
pub use types::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput,
    MidOutput, SpecId, Stt, SttEvent, TextKind, TextRange, ToolCall, ToolResult, Tts, TtsInput,
    TtsOutput, TurnId, Usage,
};
