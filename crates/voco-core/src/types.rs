//! Core value types, errors and the three plug-in traits (`Stt`, `Mid`, `Tts`).
//!
//! Every event travels in an [`Event`] envelope that carries the turn it belongs to and
//! a sequence number that rises within that turn, so late events of a cancelled turn can
//! be recognised and dropped (see [`crate::TurnGate`]). The streaming traits are
//! tokio-free: they take and return boxed `futures` streams.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::stream::BoxStream;

use crate::history::History;
use crate::latency::TraceError;

/// Identifier of one user turn and the agent's reply to it.
///
/// A `TurnManager` allocates ids from 0 and they only grow, so a larger id is always a
/// later turn. The wrapped number has no other meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TurnId(pub u64);

/// Identifier of one speculative run: a reply started on a stable partial transcript
/// before the user has finished speaking.
///
/// Allocated from 0 by the turn manager, independently of [`TurnId`]; the newtype keeps
/// the two from being mixed up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpecId(pub u64);

/// Half-open range of byte offsets into the text a turn has sent to TTS so far
/// (cumulative over the turn, not per delta). The ends fall on `char` boundaries.
pub type TextRange = Range<usize>;

/// A chunk of mono audio.
///
/// Use [`AudioFrame::new`]; the struct is `#[non_exhaustive]` so fields can be added.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AudioFrame {
    /// Samples as `f32`, nominally in `-1.0..=1.0`, one value per sample period.
    pub samples: Vec<f32>,
    /// Sampling rate of `samples` in hertz.
    pub sample_rate: u32,
}

impl AudioFrame {
    /// Creates a frame from `samples` taken at `sample_rate` hertz.
    pub fn new(samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            samples,
            sample_rate,
        }
    }
}

/// Envelope that stamps a payload with the turn it belongs to and its order.
///
/// Use [`Event::new`], or `EventBus::emit` to number events automatically.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Event<T> {
    /// Turn this event belongs to.
    pub turn_id: TurnId,
    /// Position of the event within its turn's stream. Each stage numbers its own output
    /// from 0, and a [`crate::TurnGate`] drops an event whose `seq` is not above the highest
    /// one it has already admitted for the turn.
    pub seq: u64,
    /// The payload, for example an [`SttEvent`] or a [`MidOutput`].
    pub kind: T,
}

impl<T> Event<T> {
    /// Wraps `kind` as event number `seq` of turn `turn_id`.
    pub fn new(turn_id: TurnId, seq: u64, kind: T) -> Self {
        Self { turn_id, seq, kind }
    }
}

/// Error type shared by every voco-core API and the plug-in traits.
///
/// `#[non_exhaustive]`: match with a wildcard arm.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The work was stopped by its [`CancelToken`] or a cancel message.
    Cancelled,
    /// The input or combination is not supported, for example a middle whose capabilities
    /// are neither text in and text out nor audio in and audio out, or a sample rate of
    /// zero. The text says what was refused.
    Unsupported(String),
    /// A plug-in backend (STT, middle or TTS) failed. The text is the backend's own
    /// description.
    Backend(String),
    /// A signal or call arrived in a state that does not accept it, such as an `EndOfTurn`
    /// while listening. The state is left unchanged. The text names the signal and the state.
    InvalidTransition(String),
    /// The latency tracer rejected a record (an evicted turn or a clock that went
    /// backwards). Also reachable as the error's `source`.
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

/// What a component can take in and emit, declared when it is registered.
///
/// The pipeline wires itself from these flags: text in and text out gets STT before it
/// and TTS after it; audio in and audio out skips them. `Default` sets every flag to
/// `false` and the rate list to empty; use the same-named setters to build one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Capabilities {
    /// The component accepts text input.
    pub takes_text: bool,
    /// The component accepts audio input.
    pub takes_audio: bool,
    /// The component produces text output.
    pub emits_text: bool,
    /// The component produces audio output.
    pub emits_audio: bool,
    /// The component can start work on a partial transcript and have it cancelled or
    /// promoted later.
    pub can_speculate: bool,
    /// The component decides turn-taking itself (a duplex model); the pipeline keeps echo
    /// cancellation, playback tracking, cancellation and metrics.
    pub native_turn_taking: bool,
    /// Audio sampling rates in hertz the component accepts or produces. Empty when it
    /// handles no audio.
    pub sample_rates: Vec<u32>,
    /// The component needs a GPU. Informational only.
    pub needs_gpu: bool,
}

impl Capabilities {
    /// Sets [`Capabilities::takes_text`].
    pub fn takes_text(mut self, value: bool) -> Self {
        self.takes_text = value;
        self
    }
    /// Sets [`Capabilities::takes_audio`].
    pub fn takes_audio(mut self, value: bool) -> Self {
        self.takes_audio = value;
        self
    }
    /// Sets [`Capabilities::emits_text`].
    pub fn emits_text(mut self, value: bool) -> Self {
        self.emits_text = value;
        self
    }
    /// Sets [`Capabilities::emits_audio`].
    pub fn emits_audio(mut self, value: bool) -> Self {
        self.emits_audio = value;
        self
    }
    /// Sets [`Capabilities::can_speculate`].
    pub fn can_speculate(mut self, value: bool) -> Self {
        self.can_speculate = value;
        self
    }
    /// Sets [`Capabilities::native_turn_taking`].
    pub fn native_turn_taking(mut self, value: bool) -> Self {
        self.native_turn_taking = value;
        self
    }
    /// Sets [`Capabilities::sample_rates`].
    pub fn sample_rates(mut self, value: Vec<u32>) -> Self {
        self.sample_rates = value;
        self
    }
    /// Sets [`Capabilities::needs_gpu`].
    pub fn needs_gpu(mut self, value: bool) -> Self {
        self.needs_gpu = value;
        self
    }
}

/// Shared flag that tells a running stage to stop.
///
/// Clones share one flag, so cancelling any clone cancels all of them. A backend checks
/// [`CancelToken::is_cancelled`] and stops yielding events once it is set. The flag never
/// resets; a new turn gets a new token.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Creates a token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }
    /// Cancels this token and every clone of it. Calling it again has no effect.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    /// Returns `true` once any clone has been cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// An event from a speech-to-text backend, sent in an [`Event`] envelope.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SttEvent {
    /// A transcript of the current utterance that may still change.
    Partial {
        /// The whole transcript so far, replacing earlier partials.
        text: String,
        /// Length in bytes of the leading part of `text` that the backend will not change.
        stable_prefix_len: usize,
    },
    /// The finished transcript of an utterance.
    Final {
        /// The final transcript.
        text: String,
        /// Start of the speech in milliseconds.
        start_ms: u64,
        /// End of the speech in milliseconds.
        end_ms: u64,
    },
    /// The backend changed text it had already reported.
    Revision {
        /// Byte offset in the earlier transcript from which the text is replaced.
        replaces_from: usize,
    },
    /// The backend heard speech begin.
    SpeechStarted,
    /// The backend heard speech end.
    SpeechStopped,
    /// Optional estimate that the user has finished their turn.
    EndOfTurnHint {
        /// Probability that the turn is over, from 0.0 to 1.0.
        p: f32,
    },
}

/// Whether user text is still changing or settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextKind {
    /// The text may still change.
    Partial,
    /// The text is final.
    Final,
}

/// What a cancel applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CancelTarget {
    /// A whole turn and everything that follows from it.
    Turn(TurnId),
    /// One speculative run only; the turn goes on.
    Spec(SpecId),
}

/// A request from the middle component to run a tool.
///
/// Arguments stay a string so the core needs no JSON dependency.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolCall {
    /// Identifier the matching [`ToolResult`] repeats.
    pub id: String,
    /// Name of the tool to run.
    pub name: String,
    /// Arguments for the tool, usually a JSON document; the core does not parse it.
    pub arguments: String,
}

impl ToolCall {
    /// Creates a call to tool `name` with the given `arguments`, identified by `id`.
    pub fn new(id: String, name: String, arguments: String) -> Self {
        Self {
            id,
            name,
            arguments,
        }
    }
}

/// The outcome of a [`ToolCall`], sent back to the middle component.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolResult {
    /// The `id` of the [`ToolCall`] this answers.
    pub id: String,
    /// What the tool returned.
    pub output: String,
}

impl ToolResult {
    /// Creates the result `output` for the call identified by `id`.
    pub fn new(id: String, output: String) -> Self {
        Self { id, output }
    }
}

/// Token counts for one reply; `Default` is zero for both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Usage {
    /// Tokens read by the model.
    pub input_tokens: u64,
    /// Tokens produced by the model.
    pub output_tokens: u64,
}

impl Usage {
    /// Creates a usage record.
    pub fn new(input_tokens: u64, output_tokens: u64) -> Self {
        Self {
            input_tokens,
            output_tokens,
        }
    }
}

/// Input to the middle component (an LLM, a speech-to-speech model or a router).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MidInput {
    /// What was said before the user's text, oldest first. It is sent before the text it belongs to and does not contain it, and only when something was said before. A second one in the same run replaces the first. An agent reply that was cut short is in it only as far as the user heard it.
    History(History),
    /// Text the user said.
    UserText {
        /// Whether the text is partial or final.
        kind: TextKind,
        /// The text.
        text: String,
        /// `true` when the text starts a speculative run that may be cancelled or promoted.
        speculative: bool,
    },
    /// Audio from the user. Only sent when the middle takes audio.
    UserAudio {
        /// The audio.
        frame: AudioFrame,
    },
    /// The user cut the agent off.
    Interrupted {
        /// The part of the agent's reply the user actually heard; the rest is dropped.
        heard_text: String,
    },
    /// The answer to an earlier [`MidOutput::ToolCall`].
    ToolResult(ToolResult),
    /// Stop work on a turn or a speculation.
    Cancel(CancelTarget),
}

/// Output of the middle component.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MidOutput {
    /// A piece of the reply text, to be appended to the text so far.
    TextDelta {
        /// The text piece.
        text: String,
    },
    /// A piece of reply audio. Only emitted when the middle emits audio.
    AudioFrame {
        /// The audio.
        frame: AudioFrame,
    },
    /// The model asks for a tool to be run.
    ToolCall(ToolCall),
    /// The reply ended without an error; `usage` counts its tokens. It may still lack its end: nothing here tells if the model stopped at its length limit.
    Done {
        /// Token counts for the reply.
        usage: Usage,
    },
    /// The middle failed mid-stream; `message` describes why.
    Error {
        /// Description of the failure.
        message: String,
    },
}

/// Input to a text-to-speech backend.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TtsInput {
    /// More text to speak, appended to the turn's text so far.
    Text {
        /// The text to append.
        delta: String,
    },
    /// No more text is coming for now; finish speaking what was sent.
    Flush,
    /// Drop everything queued for `turn_id`.
    Cancel {
        /// Turn whose queue is dropped.
        turn_id: TurnId,
    },
}

/// Output of a text-to-speech backend.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TtsOutput {
    /// Synthesised audio.
    Audio {
        /// The audio.
        frame: AudioFrame,
        /// Bytes of the turn's cumulative text this audio speaks, used to work out what the
        /// user heard.
        covers_text_range: TextRange,
    },
    /// Everything flushed so far has been spoken.
    Done,
}

/// Stream of enveloped events from a backend; an `Err` item reports a failure.
pub type EventStream<T> = BoxStream<'static, Result<Event<T>, Error>>;

/// A speech-to-text backend: audio frames in, [`SttEvent`]s out.
pub trait Stt: Send + Sync {
    /// Declares what this backend takes and emits.
    fn capabilities(&self) -> Capabilities;
    /// Starts a run over `audio` and returns its events.
    ///
    /// The backend stops yielding once `cancel` is set. One backend serves many runs.
    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent>;
}

/// The middle component: [`MidInput`] in, [`MidOutput`] out.
///
/// It may be a text LLM, a speech-to-speech model, a rules engine or a router.
pub trait Mid: Send + Sync {
    /// Declares what this backend takes and emits.
    fn capabilities(&self) -> Capabilities;
    /// Starts a run over `input` and returns its events.
    ///
    /// The backend stops yielding once `cancel` is set. One backend serves many runs.
    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput>;
}

/// A text-to-speech backend: [`TtsInput`] in, [`TtsOutput`] out.
pub trait Tts: Send + Sync {
    /// Declares what this backend takes and emits.
    fn capabilities(&self) -> Capabilities;
    /// Starts a run over `input` and returns its events.
    ///
    /// The backend stops yielding once `cancel` is set and drops its queue on a
    /// [`TtsInput::Cancel`]. One backend serves many runs.
    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput>;
}
