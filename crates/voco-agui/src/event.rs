use serde::{Deserialize, Serialize};

/// One AG-UI event, serialised as JSON with a `type` tag in
/// `SCREAMING_SNAKE_CASE` and camelCase field names.
///
/// A run opens with [`AguiEvent::RunStarted`] and closes with exactly one of
/// [`AguiEvent::RunFinished`] or [`AguiEvent::RunError`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "SCREAMING_SNAKE_CASE",
    rename_all_fields = "camelCase"
)]
#[non_exhaustive]
pub enum AguiEvent {
    /// A run has begun.
    RunStarted {
        /// Conversation the run belongs to.
        thread_id: String,
        /// Identifier of this run.
        run_id: String,
    },
    /// A run has ended without an error, successfully or because it was cancelled.
    RunFinished {
        /// Conversation the run belongs to.
        thread_id: String,
        /// Identifier of the run that ended.
        run_id: String,
        /// How the run ended; left out of the JSON when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<RunOutcome>,
        /// Token counts reported for the run; left out of the JSON when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<Vec<TokenUsage>>,
    },
    /// A run has failed and ended, closing anything still open.
    RunError {
        /// Human-readable description of the failure.
        message: String,
        /// Machine-readable error code; left out of the JSON when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    /// A text message has begun.
    TextMessageStart {
        /// Identifier shared by every event of this message.
        message_id: String,
        /// Who the message is from; left out of the JSON when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<TextRole>,
    },
    /// A piece of text appended to an open message.
    TextMessageContent {
        /// Identifier of the message the text belongs to.
        message_id: String,
        /// Text to append.
        delta: String,
    },
    /// A text message is complete.
    TextMessageEnd {
        /// Identifier of the message that ended.
        message_id: String,
    },
    /// A tool call has begun.
    ToolCallStart {
        /// Identifier shared by every event of this tool call.
        tool_call_id: String,
        /// Name of the tool being called.
        tool_call_name: String,
        /// Message the call belongs to; left out of the JSON when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_message_id: Option<String>,
    },
    /// A piece of the arguments of an open tool call.
    ToolCallArgs {
        /// Identifier of the tool call the arguments belong to.
        tool_call_id: String,
        /// Argument text to append; the full arguments are JSON.
        delta: String,
    },
    /// A tool call's arguments are complete.
    ToolCallEnd {
        /// Identifier of the tool call that ended.
        tool_call_id: String,
    },
    /// An application-specific event carried by AG-UI's `CUSTOM` type.
    Custom(CustomEvent),
}

/// The voco-specific payloads of an [`AguiEvent::Custom`] event, tagged by
/// `name` with the payload in `value`. An unknown name does not deserialise.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", content = "value")]
#[non_exhaustive]
pub enum CustomEvent {
    /// A speech-to-text transcript, named `voco.transcript` in the JSON.
    #[serde(rename = "voco.transcript")]
    Transcript(Transcript),
    /// How much of a turn's speech has been played, named `voco.playback` in the JSON.
    #[serde(rename = "voco.playback")]
    Playback(Playback),
    /// The part of an interrupted reply that the user heard, named `voco.heard` in the JSON.
    #[serde(rename = "voco.heard")]
    Heard(Heard),
}

/// The payload of a `voco.heard` event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Heard {
    /// Number of the voco turn whose reply was interrupted; `turnId` in the JSON.
    pub turn_id: u64,
    /// The text the user heard, which may be empty.
    pub text: String,
}

impl Heard {
    /// Builds a report that the user heard `text` of the reply of turn `turn_id`.
    pub fn new(turn_id: u64, text: impl Into<String>) -> Self {
        Self {
            turn_id,
            text: text.into(),
        }
    }
}

/// The payload of a `voco.playback` event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Playback {
    /// Number of the voco turn whose speech is playing; `turnId` in the JSON.
    pub turn_id: u64,
    /// Text-to-speech sample frames played so far; `playedFrames` in the JSON.
    pub played_frames: u64,
}

impl Playback {
    /// Builds a progress report: `played_frames` frames of turn `turn_id` have played.
    pub fn new(turn_id: u64, played_frames: u64) -> Self {
        Self {
            turn_id,
            played_frames,
        }
    }
}

/// The payload of a `voco.transcript` event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Transcript {
    /// The transcribed text.
    pub text: String,
    /// Whether the text is final and will not be revised; `final` in the JSON.
    #[serde(rename = "final")]
    pub is_final: bool,
    /// Number of the voco turn the transcript belongs to; `turnId` in the JSON.
    pub turn_id: u64,
}

impl Transcript {
    /// Builds a transcript of `text` for turn `turn_id`; `is_final` says
    /// whether the text is final (will not be revised).
    pub fn new(text: impl Into<String>, is_final: bool, turn_id: u64) -> Self {
        Self {
            text: text.into(),
            is_final,
            turn_id,
        }
    }
}

/// How a run ended, serialised as `{"type": "success"}` or `{"type": "cancelled"}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
#[non_exhaustive]
pub enum RunOutcome {
    /// The run completed normally.
    Success,
    /// The run was stopped on purpose, for example by a barge-in or a cancel.
    Cancelled,
}

/// The author of a text message, serialised in lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum TextRole {
    /// The message is the assistant's reply.
    Assistant,
}

/// Token counts for a run. A count the backend did not report is `None` and is
/// left out of the JSON.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TokenUsage {
    /// Tokens read by the model; `inputTokens` in the JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    /// Tokens written by the model; `outputTokens` in the JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    /// Input and output tokens together; `totalTokens` in the JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<u64>,
}

impl TokenUsage {
    /// Builds a usage record from input and output counts; the total is their
    /// sum, or `None` if the sum overflows `u64`.
    pub fn new(input_tokens: u64, output_tokens: u64) -> Self {
        Self {
            input_tokens: Some(input_tokens),
            output_tokens: Some(output_tokens),
            total_tokens: input_tokens.checked_add(output_tokens),
        }
    }
}
