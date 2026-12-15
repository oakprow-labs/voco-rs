//! Core types and traits of the voco-rs voice pipeline.

mod bench;
mod fakes;
mod harness;
mod latency;
mod turns;
mod types;

pub use bench::{BenchTurn, BenchmarkRun, StageDelays, run_benchmark};
pub use fakes::{EchoMid, LoopbackAudioMid, ScriptedStt, ScriptedTts};
pub use harness::{ConversationReport, Stage, run_conversation};
pub use latency::{
    Clock, LatencyReport, LatencyRow, LatencyTracer, ManualClock, Mark, MonotonicClock, RowSummary,
    TraceError, TurnTrace, percentile,
};
pub use turns::{EventBus, TurnAction, TurnGate, TurnManager, TurnSignal, TurnState};
pub use types::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput,
    MidOutput, SpecId, Stt, SttEvent, TextKind, TextRange, ToolCall, ToolResult, Tts, TtsInput,
    TtsOutput, TurnId, Usage,
};
