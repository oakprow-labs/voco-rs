//! Core types and traits of the voco-rs voice pipeline.

mod bench;
mod chunk;
mod duplex;
mod fakes;
mod harness;
mod history;
mod latency;
mod overlap;
mod speculation;
mod turns;
mod types;

pub use bench::{
    BenchTurn, BenchmarkOptions, BenchmarkRun, StageDelays, run_benchmark, run_benchmark_with,
};
pub use chunk::{ChunkerConfig, Phrase, TextChunker};
pub use duplex::{Conversation, ConversationStep};
pub use fakes::{EchoMid, LoopbackAudioMid, ScriptedMid, ScriptedStt, ScriptedTts};
pub use harness::{ConversationReport, Stage, run_conversation};
pub use history::{HeardTextTracker, History, HistoryEntry, PlayedUpTo, Role};
pub use latency::{
    Clock, LatencyReport, LatencyRow, LatencyTracer, ManualClock, Mark, MonotonicClock, RowSummary,
    TraceError, TurnTrace, percentile,
};
pub use overlap::{OverlapClass, OverlapClassifier, OverlapConfig, OverlapCounts, OverlapInput};
pub use speculation::{
    PromotedTts, SpeculationAction, SpeculationConfig, SpeculationOutcome, SpeculationStats,
    Speculator, TtsRoute,
};
pub use turns::{EventBus, TurnAction, TurnGate, TurnManager, TurnSignal, TurnState};
pub use types::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput,
    MidOutput, SpecId, Stt, SttEvent, TextKind, TextRange, ToolCall, ToolResult, Tts, TtsInput,
    TtsOutput, TurnId, Usage,
};
