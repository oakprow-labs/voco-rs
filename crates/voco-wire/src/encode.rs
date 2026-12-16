use std::fmt::{self, Write};

use voco_core::{AudioFrame, Event, MidOutput, Stage, SttEvent, TtsOutput};

use crate::{MAX_LINE_BYTES, WIRE_VERSION};

/// Why an event could not be encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WireError {
    /// The event has a variant with no wire form. Holds the stage name, such as `"mid"`.
    UnknownVariant(&'static str),
    /// The encoded line is over [`MAX_LINE_BYTES`].
    #[non_exhaustive]
    LineTooLong {
        /// The length of the line in bytes, without a newline.
        bytes: usize,
    },
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVariant(stage) => write!(f, "{stage} event variant has no wire form"),
            Self::LineTooLong { bytes } => write!(
                f,
                "a wire line of {bytes} bytes is over the limit of {MAX_LINE_BYTES} bytes"
            ),
        }
    }
}

impl std::error::Error for WireError {}

/// One encoded event: its JSON line and, when it carries samples, the audio sent beside it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Encoded {
    /// The JSON line, without a newline.
    pub json: String,
    /// The frame the line's `"audio"` id refers to, or `None` if the event has no audio.
    pub audio: Option<AudioFrame>,
}

/// Encodes events into wire lines. It numbers the audio frames it sees, from 0, so keep one encoder for one conversation.
#[derive(Debug, Default)]
pub struct Encoder {
    audio_count: u64,
}

impl Encoder {
    /// A new encoder whose first audio frame is numbered 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Encodes `event` as one JSON line. Fails with [`WireError::LineTooLong`] if the line is over [`MAX_LINE_BYTES`]; the audio numbering does not advance for a failed event.
    pub fn encode<T: WireKind>(&mut self, event: &Event<T>) -> Result<Encoded, WireError> {
        let mut json = String::new();
        let mut audio = None;
        let stage = match T::STAGE {
            Stage::Stt => "stt",
            Stage::Mid => "mid",
            _ => "tts",
        };
        let _ = write!(
            json,
            r#"{{"v":{WIRE_VERSION},"stage":"{stage}","turn_id":{},"seq":{},"kind":"#,
            event.turn_id.0, event.seq
        );
        let mut body = Body {
            out: &mut json,
            next_audio_id: self.audio_count,
            audio: &mut audio,
        };
        event.kind.write(&mut body)?;
        json.push('}');
        if json.len() > MAX_LINE_BYTES {
            return Err(WireError::LineTooLong { bytes: json.len() });
        }
        if audio.is_some() {
            self.audio_count += 1;
        }
        Ok(Encoded { json, audio })
    }
}

pub struct Body<'a> {
    out: &'a mut String,
    next_audio_id: u64,
    audio: &'a mut Option<AudioFrame>,
}

impl Body<'_> {
    fn raw(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn string(&mut self, text: &str) {
        self.out.push('"');
        for c in text.chars() {
            match c {
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                c if c < ' ' => {
                    let _ = write!(self.out, "\\u{:04x}", u32::from(c));
                }
                c => self.out.push(c),
            }
        }
        self.out.push('"');
    }

    fn number(&mut self, value: impl fmt::Display) {
        let _ = write!(self.out, "{value}");
    }

    fn float(&mut self, value: f32) {
        if value.is_finite() {
            self.number(value);
        } else {
            self.raw("null");
        }
    }

    fn audio(&mut self, frame: &AudioFrame) {
        let _ = write!(
            self.out,
            r#"{{"id":{},"sample_rate":{},"samples":{}}}"#,
            self.next_audio_id,
            frame.sample_rate,
            frame.samples.len()
        );
        *self.audio = Some(frame.clone());
    }
}

mod sealed {
    pub trait Sealed {}
}

/// An event payload type the [`Encoder`] can encode: [`SttEvent`], [`MidOutput`] and [`TtsOutput`]. The trait is sealed.
pub trait WireKind: sealed::Sealed {
    /// The pipeline stage whose events this type carries.
    const STAGE: Stage;
    #[doc(hidden)]
    fn write(&self, body: &mut Body<'_>) -> Result<(), WireError>;
}

impl sealed::Sealed for SttEvent {}
impl sealed::Sealed for MidOutput {}
impl sealed::Sealed for TtsOutput {}

impl WireKind for SttEvent {
    const STAGE: Stage = Stage::Stt;

    fn write(&self, b: &mut Body<'_>) -> Result<(), WireError> {
        match self {
            Self::Partial {
                text,
                stable_prefix_len,
            } => {
                b.raw(r#"{"type":"partial","text":"#);
                b.string(text);
                b.raw(r#","stable_prefix_len":"#);
                b.number(stable_prefix_len);
            }
            Self::Final {
                text,
                start_ms,
                end_ms,
            } => {
                b.raw(r#"{"type":"final","text":"#);
                b.string(text);
                b.raw(r#","start_ms":"#);
                b.number(start_ms);
                b.raw(r#","end_ms":"#);
                b.number(end_ms);
            }
            Self::Revision { replaces_from } => {
                b.raw(r#"{"type":"revision","replaces_from":"#);
                b.number(replaces_from);
            }
            Self::SpeechStarted => b.raw(r#"{"type":"speech_started""#),
            Self::SpeechStopped => b.raw(r#"{"type":"speech_stopped""#),
            Self::EndOfTurnHint { p } => {
                b.raw(r#"{"type":"end_of_turn_hint","p":"#);
                b.float(*p);
            }
            _ => return Err(WireError::UnknownVariant("stt")),
        }
        b.raw("}");
        Ok(())
    }
}

impl WireKind for MidOutput {
    const STAGE: Stage = Stage::Mid;

    fn write(&self, b: &mut Body<'_>) -> Result<(), WireError> {
        match self {
            Self::TextDelta { text } => {
                b.raw(r#"{"type":"text_delta","text":"#);
                b.string(text);
            }
            Self::AudioFrame { frame } => {
                b.raw(r#"{"type":"audio","audio":"#);
                b.audio(frame);
            }
            Self::ToolCall(call) => {
                b.raw(r#"{"type":"tool_call","id":"#);
                b.string(&call.id);
                b.raw(r#","name":"#);
                b.string(&call.name);
                b.raw(r#","arguments":"#);
                b.string(&call.arguments);
            }
            Self::Done { usage } => {
                b.raw(r#"{"type":"done","input_tokens":"#);
                b.number(usage.input_tokens);
                b.raw(r#","output_tokens":"#);
                b.number(usage.output_tokens);
            }
            Self::Error { message } => {
                b.raw(r#"{"type":"error","message":"#);
                b.string(message);
            }
            _ => return Err(WireError::UnknownVariant("mid")),
        }
        b.raw("}");
        Ok(())
    }
}

impl WireKind for TtsOutput {
    const STAGE: Stage = Stage::Tts;

    fn write(&self, b: &mut Body<'_>) -> Result<(), WireError> {
        match self {
            Self::Audio {
                frame,
                covers_text_range,
            } => {
                b.raw(r#"{"type":"audio","audio":"#);
                b.audio(frame);
                b.raw(r#","covers_text_range":["#);
                b.number(covers_text_range.start);
                b.raw(",");
                b.number(covers_text_range.end);
                b.raw("]");
            }
            Self::Done => b.raw(r#"{"type":"done""#),
            _ => return Err(WireError::UnknownVariant("tts")),
        }
        b.raw("}");
        Ok(())
    }
}
