use serde_json::{Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use voco_core::{
    AudioFrame, Capabilities, Event, MidOutput, SpecId, SttEvent, TtsOutput, TurnId, Usage,
};
use voco_core::{ToolCall, ToolResult};
use voco_wire::{MAX_LINE_BYTES, WIRE_VERSION};

use crate::launch::BoxReader;
use crate::websocket::{Boundaries, Received};

const MAX_LINE: u64 = MAX_LINE_BYTES as u64;
const MAX_SAMPLES: u64 = 1 << 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Stt,
    Mid,
    Tts,
}

impl Role {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Stt => "stt",
            Self::Mid => "mid",
            Self::Tts => "tts",
        }
    }
}

pub(crate) fn hello(role: Role) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"hello","role":"{}"}}"#,
        role.name()
    )
}

pub(crate) fn hello_reply(role: Role, caps: &Capabilities) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"hello","role":"{}","capabilities":{{"takes_text":{},"takes_audio":{},"emits_text":{},"emits_audio":{},"can_speculate":{},"native_turn_taking":{},"sample_rates":{:?},"needs_gpu":{}}}}}"#,
        role.name(),
        caps.takes_text,
        caps.takes_audio,
        caps.emits_text,
        caps.emits_audio,
        caps.can_speculate,
        caps.native_turn_taking,
        caps.sample_rates,
        caps.needs_gpu
    )
}

pub(crate) fn error(message: &str) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"error","message":{}}}"#,
        Value::from(message)
    )
}

pub(crate) fn end() -> String {
    format!(r#"{{"v":{WIRE_VERSION},"type":"end"}}"#)
}

pub(crate) fn cancel(turn: Option<TurnId>) -> String {
    match turn {
        Some(turn) => format!(
            r#"{{"v":{WIRE_VERSION},"type":"cancel","turn_id":{}}}"#,
            turn.0
        ),
        None => format!(r#"{{"v":{WIRE_VERSION},"type":"cancel"}}"#),
    }
}

fn audio_object(id: u64, frame: &AudioFrame) -> String {
    format!(
        r#""audio":{{"id":{id},"sample_rate":{},"samples":{}}}"#,
        frame.sample_rate,
        frame.samples.len()
    )
}

pub(crate) fn audio(id: u64, frame: &AudioFrame) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"audio",{}}}"#,
        audio_object(id, frame)
    )
}

pub(crate) fn cancel_spec(spec: SpecId) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"cancel","spec_id":{}}}"#,
        spec.0
    )
}

pub(crate) fn user_text(
    turn: TurnId,
    seq: u64,
    partial: bool,
    text: &str,
    speculative: bool,
) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"user_text","turn_id":{},"seq":{seq},"text_kind":"{}","text":{},"speculative":{speculative}}}"#,
        turn.0,
        if partial { "partial" } else { "final" },
        Value::from(text)
    )
}

pub(crate) fn user_audio(turn: TurnId, seq: u64, id: u64, frame: &AudioFrame) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"user_audio","turn_id":{},"seq":{seq},{}}}"#,
        turn.0,
        audio_object(id, frame)
    )
}

pub(crate) fn interrupted(turn: TurnId, seq: u64, heard_text: &str) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"interrupted","turn_id":{},"seq":{seq},"heard_text":{}}}"#,
        turn.0,
        Value::from(heard_text)
    )
}

pub(crate) fn tool_result(turn: TurnId, seq: u64, result: &ToolResult) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"tool_result","turn_id":{},"seq":{seq},"id":{},"output":{}}}"#,
        turn.0,
        Value::from(result.id.as_str()),
        Value::from(result.output.as_str())
    )
}

pub(crate) fn text(turn: TurnId, seq: u64, delta: &str) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"text","turn_id":{},"seq":{seq},"delta":{}}}"#,
        turn.0,
        Value::from(delta)
    )
}

/// The bytes `c` takes inside a JSON string once escaped.
fn escaped_len(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    }
}

/// The `text` lines that carry `delta` when no line may be over `max_line`
/// bytes before the newline (a line of exactly `max_line` is allowed). A
/// character is never split, and every line has the same `turn` and `seq`.
pub(crate) fn text_lines(turn: TurnId, seq: u64, delta: &str, max_line: usize) -> Vec<String> {
    let room = max_line.saturating_sub(text(turn, seq, "").len());
    let mut lines = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (at, c) in delta.char_indices() {
        let width = escaped_len(c);
        if used + width > room && at > start {
            lines.push(text(turn, seq, &delta[start..at]));
            (start, used) = (at, 0);
        }
        used += width;
    }
    lines.push(text(turn, seq, &delta[start..]));
    lines
}

pub(crate) fn flush(turn: TurnId, seq: u64) -> String {
    format!(
        r#"{{"v":{WIRE_VERSION},"type":"flush","turn_id":{},"seq":{seq}}}"#,
        turn.0
    )
}

pub(crate) fn samples_to_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

pub(crate) enum Incoming<T> {
    Hello {
        role: String,
        capabilities: Capabilities,
    },
    Event(Event<T>),
    ChildError(String),
}

pub(crate) trait Decode: Sized + Send + 'static {
    const ROLE: Role;
    fn decode(kind: &Map<String, Value>, audio: Option<AudioFrame>) -> Result<Self, String>;
    fn is_done(&self) -> bool;
    /// The size of the decoded text and samples.
    fn bytes(&self) -> usize;
}

pub(crate) struct Reader {
    inner: BufReader<BoxReader>,
    next_audio: u64,
    max_line: u64,
    boundaries: Option<Boundaries>,
}

impl Reader {
    pub(crate) fn new(reader: BoxReader) -> Self {
        Self::with_line_limit(reader, MAX_LINE)
    }

    pub(crate) fn with_line_limit(reader: BoxReader, max_line: u64) -> Self {
        Self {
            inner: BufReader::new(reader),
            next_audio: 0,
            max_line,
            boundaries: None,
        }
    }

    /// Holds a transport of whole messages to one text message a line and one
    /// binary message for the samples of a frame.
    pub(crate) fn framed(mut self, boundaries: Option<Boundaries>) -> Self {
        self.boundaries = boundaries;
        self
    }

    /// The next message as a JSON object with a supported `v`, or `None` once
    /// the peer has closed its output.
    pub(crate) async fn message(&mut self) -> Result<Option<Map<String, Value>>, String> {
        let mut line = Vec::new();
        let max_line = self.max_line;
        if let Some(boundaries) = &self.boundaries {
            let ended = self
                .inner
                .fill_buf()
                .await
                .map_err(|e| format!("reading from the child: {e}"))?
                .is_empty();
            if let Some(Received::Binary(_)) = boundaries.first() {
                return Err("malformed message: a binary message where a line was expected".into());
            }
            if ended {
                return Ok(None);
            }
        }
        let read = (&mut self.inner)
            .take(max_line + 1)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|e| format!("reading from the child: {e}"))?;
        if read == 0 {
            return Ok(None);
        }
        if line.last() != Some(&b'\n') {
            return Err(if read as u64 > max_line {
                format!("malformed message: a line is longer than {max_line} bytes")
            } else {
                "malformed message: the output ended inside a line".into()
            });
        }
        if let Some(Received::Text(len)) = self.boundaries.as_ref().and_then(Boundaries::take)
            && line.len() != len + 1
        {
            return Err("malformed message: a text message holds more than one line".into());
        }
        let value: Value =
            serde_json::from_slice(&line).map_err(|e| format!("malformed message: {e}"))?;
        let Value::Object(message) = value else {
            return Err("malformed message: not a JSON object".into());
        };
        match message.get("v").and_then(Value::as_u64) {
            Some(v) if v == u64::from(WIRE_VERSION) => Ok(Some(message)),
            Some(v) => Err(format!("unsupported wire version {v}")),
            None => Err("message has no wire version".into()),
        }
    }

    /// The next message, or `None` once the child has closed its output.
    pub(crate) async fn next<T: Decode>(&mut self) -> Result<Option<Incoming<T>>, String> {
        let Some(message) = self.message().await? else {
            return Ok(None);
        };
        if let Some(kind) = message.get("type") {
            return control(kind, &message).map(Some);
        }
        self.event(&message)
            .await
            .map(|event| Some(Incoming::Event(event)))
    }

    async fn event<T: Decode>(&mut self, message: &Map<String, Value>) -> Result<Event<T>, String> {
        let stage = message.get("stage").and_then(Value::as_str);
        if stage != Some(T::ROLE.name()) {
            return Err(format!(
                "event for stage {}, expected stage {}",
                stage.unwrap_or("(none)"),
                T::ROLE.name()
            ));
        }
        let turn_id = TurnId(uint(message, "turn_id")?);
        let seq = uint(message, "seq")?;
        let Some(Value::Object(kind)) = message.get("kind") else {
            return Err("malformed message: event without a kind object".into());
        };
        let audio = match kind.get("audio") {
            Some(Value::Object(audio)) => Some(self.audio(audio).await?),
            Some(_) => return Err("malformed message: audio is not an object".into()),
            None => None,
        };
        Ok(Event::new(turn_id, seq, T::decode(kind, audio)?))
    }

    pub(crate) async fn audio(&mut self, audio: &Map<String, Value>) -> Result<AudioFrame, String> {
        let id = uint(audio, "id")?;
        if id != self.next_audio {
            return Err(format!("audio id {id}, expected {}", self.next_audio));
        }
        let sample_rate = u32::try_from(uint(audio, "sample_rate")?)
            .map_err(|_| "malformed message: sample_rate out of range".to_string())?;
        let samples = uint(audio, "samples")?;
        if samples > MAX_SAMPLES {
            return Err(format!(
                "audio frame of {samples} samples is over the limit of {MAX_SAMPLES}"
            ));
        }
        let mut bytes = vec![0; samples as usize * 4];
        if let Some(boundaries) = &self.boundaries
            && !bytes.is_empty()
        {
            self.inner
                .fill_buf()
                .await
                .map_err(|e| format!("reading from the child: {e}"))?;
            let found = match boundaries.take() {
                Some(Received::Binary(len)) if len == bytes.len() => None,
                Some(Received::Binary(len)) => Some(format!("a binary message of {len} bytes")),
                Some(Received::Text(len)) => Some(format!("a text message of {len} bytes")),
                None => None,
            };
            if let Some(found) = found {
                return Err(format!(
                    "malformed message: the {samples} samples of a frame must be one binary message of {} bytes, got {found}",
                    bytes.len()
                ));
            }
        }
        self.inner
            .read_exact(&mut bytes)
            .await
            .map_err(|e| format!("the child closed its output inside an audio frame: {e}"))?;
        self.next_audio += 1;
        let samples = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Ok(AudioFrame::new(samples, sample_rate))
    }
}

fn control<T>(kind: &Value, message: &Map<String, Value>) -> Result<Incoming<T>, String> {
    match kind.as_str() {
        Some("hello") => Ok(Incoming::Hello {
            role: string(message, "role")?,
            capabilities: capabilities(message.get("capabilities"))?,
        }),
        Some("error") => Ok(Incoming::ChildError(string(message, "message")?)),
        _ => Err(format!("unknown message type {kind}")),
    }
}

fn capabilities(value: Option<&Value>) -> Result<Capabilities, String> {
    let Some(Value::Object(caps)) = value else {
        return Err("malformed message: hello without a capabilities object".into());
    };
    let flag = |name: &str| caps.get(name).and_then(Value::as_bool).unwrap_or(false);
    let sample_rates = match caps.get("sample_rates") {
        None => Vec::new(),
        Some(Value::Array(rates)) => rates
            .iter()
            .map(|rate| {
                rate.as_u64()
                    .and_then(|rate| u32::try_from(rate).ok())
                    .ok_or_else(|| format!("malformed message: sample rate {rate}"))
            })
            .collect::<Result<_, _>>()?,
        Some(other) => return Err(format!("malformed message: sample_rates {other}")),
    };
    Ok(Capabilities::default()
        .takes_text(flag("takes_text"))
        .takes_audio(flag("takes_audio"))
        .emits_text(flag("emits_text"))
        .emits_audio(flag("emits_audio"))
        .can_speculate(flag("can_speculate"))
        .native_turn_taking(flag("native_turn_taking"))
        .sample_rates(sample_rates)
        .needs_gpu(flag("needs_gpu")))
}

pub(crate) fn uint(object: &Map<String, Value>, field: &str) -> Result<u64, String> {
    object
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("malformed message: {field} is not an unsigned integer"))
}

pub(crate) fn index(object: &Map<String, Value>, field: &str) -> Result<usize, String> {
    usize::try_from(uint(object, field)?)
        .map_err(|_| format!("malformed message: {field} out of range"))
}

pub(crate) fn string(object: &Map<String, Value>, field: &str) -> Result<String, String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("malformed message: {field} is not a string"))
}

fn kind_name(kind: &Map<String, Value>) -> Result<&str, String> {
    kind.get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "malformed message: kind without a type".to_string())
}

fn no_audio(audio: Option<AudioFrame>, kind: &str) -> Result<(), String> {
    match audio {
        Some(_) => Err(format!("malformed message: {kind} carries audio")),
        None => Ok(()),
    }
}

fn audio_bytes(frame: &AudioFrame) -> usize {
    std::mem::size_of_val(frame.samples.as_slice())
}

impl Decode for SttEvent {
    const ROLE: Role = Role::Stt;

    fn decode(kind: &Map<String, Value>, audio: Option<AudioFrame>) -> Result<Self, String> {
        let name = kind_name(kind)?;
        no_audio(audio, name)?;
        Ok(match name {
            "partial" => Self::Partial {
                text: string(kind, "text")?,
                stable_prefix_len: index(kind, "stable_prefix_len")?,
            },
            "final" => Self::Final {
                text: string(kind, "text")?,
                start_ms: uint(kind, "start_ms")?,
                end_ms: uint(kind, "end_ms")?,
            },
            "revision" => Self::Revision {
                replaces_from: index(kind, "replaces_from")?,
            },
            "speech_started" => Self::SpeechStarted,
            "speech_stopped" => Self::SpeechStopped,
            "end_of_turn_hint" => Self::EndOfTurnHint {
                p: match kind.get("p") {
                    Some(Value::Null) => f32::NAN,
                    Some(p) => p
                        .as_f64()
                        .ok_or_else(|| "malformed message: p is not a number".to_string())?
                        as f32,
                    None => return Err("malformed message: end_of_turn_hint without p".into()),
                },
            },
            other => return Err(format!("unknown stt event kind {other}")),
        })
    }

    fn is_done(&self) -> bool {
        false
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Partial { text, .. } | Self::Final { text, .. } => text.len(),
            _ => 0,
        }
    }
}

impl Decode for TtsOutput {
    const ROLE: Role = Role::Tts;

    fn decode(kind: &Map<String, Value>, audio: Option<AudioFrame>) -> Result<Self, String> {
        match kind_name(kind)? {
            "audio" => {
                let frame = audio
                    .ok_or_else(|| "malformed message: audio event without audio".to_string())?;
                let range = match kind.get("covers_text_range") {
                    Some(Value::Array(range)) if range.len() == 2 => range,
                    _ => return Err("malformed message: covers_text_range is not a pair".into()),
                };
                let bound = |value: &Value| {
                    value
                        .as_u64()
                        .and_then(|v| usize::try_from(v).ok())
                        .ok_or_else(|| "malformed message: covers_text_range bound".to_string())
                };
                Ok(Self::Audio {
                    frame,
                    covers_text_range: bound(&range[0])?..bound(&range[1])?,
                })
            }
            "done" => {
                no_audio(audio, "done")?;
                Ok(Self::Done)
            }
            other => Err(format!("unknown tts event kind {other}")),
        }
    }

    fn is_done(&self) -> bool {
        matches!(self, Self::Done)
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Audio { frame, .. } => audio_bytes(frame),
            _ => 0,
        }
    }
}

impl Decode for MidOutput {
    const ROLE: Role = Role::Mid;

    fn decode(kind: &Map<String, Value>, audio: Option<AudioFrame>) -> Result<Self, String> {
        let name = kind_name(kind)?;
        if name == "audio" {
            let frame =
                audio.ok_or_else(|| "malformed message: audio event without audio".to_string())?;
            return Ok(Self::AudioFrame { frame });
        }
        no_audio(audio, name)?;
        Ok(match name {
            "text_delta" => Self::TextDelta {
                text: string(kind, "text")?,
            },
            "tool_call" => Self::ToolCall(ToolCall::new(
                string(kind, "id")?,
                string(kind, "name")?,
                string(kind, "arguments")?,
            )),
            "done" => Self::Done {
                usage: Usage::new(uint(kind, "input_tokens")?, uint(kind, "output_tokens")?),
            },
            "error" => Self::Error {
                message: string(kind, "message")?,
            },
            other => return Err(format!("unknown mid event kind {other}")),
        })
    }

    fn is_done(&self) -> bool {
        false
    }

    fn bytes(&self) -> usize {
        match self {
            Self::TextDelta { text } => text.len(),
            Self::AudioFrame { frame } => audio_bytes(frame),
            Self::ToolCall(call) => call.id.len() + call.name.len() + call.arguments.len(),
            Self::Error { message } => message.len(),
            _ => 0,
        }
    }
}
