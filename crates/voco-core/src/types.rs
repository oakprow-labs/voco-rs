use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::stream::BoxStream;

use crate::latency::TraceError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TurnId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpecId(pub u64);

pub type TextRange = Range<usize>;

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AudioFrame {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl AudioFrame {
    pub fn new(samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            samples,
            sample_rate,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Event<T> {
    pub turn_id: TurnId,
    pub seq: u64,
    pub kind: T,
}

impl<T> Event<T> {
    pub fn new(turn_id: TurnId, seq: u64, kind: T) -> Self {
        Self { turn_id, seq, kind }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    Cancelled,
    Unsupported(String),
    Backend(String),
    InvalidTransition(String),
    Trace(TraceError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Cancelled => f.write_str("cancelled"),
            Error::Unsupported(text) => write!(f, "unsupported: {text}"),
            Error::Backend(text) => write!(f, "backend error: {text}"),
            Error::InvalidTransition(text) => write!(f, "invalid transition: {text}"),
            Error::Trace(error) => write!(f, "trace error: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Trace(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TraceError> for Error {
    fn from(error: TraceError) -> Self {
        Error::Trace(error)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Capabilities {
    pub takes_text: bool,
    pub takes_audio: bool,
    pub emits_text: bool,
    pub emits_audio: bool,
    pub can_speculate: bool,
    pub native_turn_taking: bool,
    pub sample_rates: Vec<u32>,
    pub needs_gpu: bool,
}

impl Capabilities {
    pub fn takes_text(mut self, value: bool) -> Self {
        self.takes_text = value;
        self
    }
    pub fn takes_audio(mut self, value: bool) -> Self {
        self.takes_audio = value;
        self
    }
    pub fn emits_text(mut self, value: bool) -> Self {
        self.emits_text = value;
        self
    }
    pub fn emits_audio(mut self, value: bool) -> Self {
        self.emits_audio = value;
        self
    }
    pub fn can_speculate(mut self, value: bool) -> Self {
        self.can_speculate = value;
        self
    }
    pub fn native_turn_taking(mut self, value: bool) -> Self {
        self.native_turn_taking = value;
        self
    }
    pub fn sample_rates(mut self, value: Vec<u32>) -> Self {
        self.sample_rates = value;
        self
    }
    pub fn needs_gpu(mut self, value: bool) -> Self {
        self.needs_gpu = value;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SttEvent {
    Partial {
        text: String,
        stable_prefix_len: usize,
    },
    Final {
        text: String,
        start_ms: u64,
        end_ms: u64,
    },
    Revision {
        replaces_from: usize,
    },
    SpeechStarted,
    SpeechStopped,
    EndOfTurnHint {
        p: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextKind {
    Partial,
    Final,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CancelTarget {
    Turn(TurnId),
    Spec(SpecId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

impl ToolCall {
    pub fn new(id: String, name: String, arguments: String) -> Self {
        Self {
            id,
            name,
            arguments,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolResult {
    pub id: String,
    pub output: String,
}

impl ToolResult {
    pub fn new(id: String, output: String) -> Self {
        Self { id, output }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl Usage {
    pub fn new(input_tokens: u64, output_tokens: u64) -> Self {
        Self {
            input_tokens,
            output_tokens,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MidInput {
    UserText {
        kind: TextKind,
        text: String,
        speculative: bool,
    },
    UserAudio {
        frame: AudioFrame,
    },
    Interrupted {
        heard_text: String,
    },
    ToolResult(ToolResult),
    Cancel(CancelTarget),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MidOutput {
    TextDelta { text: String },
    AudioFrame { frame: AudioFrame },
    ToolCall(ToolCall),
    Done { usage: Usage },
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TtsInput {
    Text { delta: String },
    Flush,
    Cancel { turn_id: TurnId },
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TtsOutput {
    Audio {
        frame: AudioFrame,
        covers_text_range: TextRange,
    },
    Done,
}

pub type EventStream<T> = BoxStream<'static, Result<Event<T>, Error>>;

pub trait Stt: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent>;
}

pub trait Mid: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput>;
}

pub trait Tts: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput>;
}
