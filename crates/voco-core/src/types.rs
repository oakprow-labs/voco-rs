use std::ops::Range;

use futures::stream::BoxStream;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TurnId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpecId(pub u64);

pub type TextRange = Range<usize>;

#[derive(Clone, Debug, PartialEq)]
pub struct AudioFrame {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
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
    pub fn takes_text(self, _value: bool) -> Self {
        self
    }
    pub fn takes_audio(self, _value: bool) -> Self {
        self
    }
    pub fn emits_text(self, _value: bool) -> Self {
        self
    }
    pub fn emits_audio(self, _value: bool) -> Self {
        self
    }
    pub fn can_speculate(self, _value: bool) -> Self {
        self
    }
    pub fn native_turn_taking(self, _value: bool) -> Self {
        self
    }
    pub fn sample_rates(self, _value: Vec<u32>) -> Self {
        self
    }
    pub fn needs_gpu(self, _value: bool) -> Self {
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct CancelToken;

impl CancelToken {
    pub fn new() -> Self {
        Self
    }
    pub fn cancel(&self) {}
    pub fn is_cancelled(&self) -> bool {
        false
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
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolResult {
    pub id: String,
    pub output: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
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
