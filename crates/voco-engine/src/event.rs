use std::time::Duration;

use voco_core::{Error, OverlapClass, OverlapCounts, TextKind, TurnId, TurnTrace};

/// Something the engine reports while it runs.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EngineEvent {
    /// The user began to speak, which started a turn. If they interrupted a reply, it starts once that is known, also if they are silent again by then. If they spoke over a reply that failed, it starts when that fails. In both cases it is the first event after the [`EngineEvent::TurnEnded`] of the reply.
    TurnStarted {
        /// The new turn.
        turn_id: TurnId,
    },
    /// The transcript of the user's utterance so far, or its final form.
    ///
    /// Only a [`TextKind::Final`] one is answered. Words reported in a turn that then fails or times out are not.
    Transcript {
        /// The turn the user is speaking in.
        turn_id: TurnId,
        /// Whether the text may still change.
        kind: TextKind,
        /// The whole transcript, replacing earlier ones of the turn.
        text: String,
    },
    /// A phrase of the reply was sent to the text-to-speech stage.
    AgentText {
        /// The turn being answered.
        turn_id: TurnId,
        /// The phrase, to be appended to the turn's earlier ones.
        text: String,
    },
    /// It was decided what a sound over the reply is, in a [`FullDuplexEngine`](crate::FullDuplexEngine). The reply has stood still since the sound was confirmed. It now goes on, or ends with [`TurnOutcome::Interrupted`]. A sound over a reply that fails before this is decided is the next turn without this event. What was said is in an [`EngineEvent::Transcript`] only if it ends the reply, as the beginning of the next turn.
    #[non_exhaustive]
    Overlap {
        /// The turn whose reply the user spoke over.
        turn_id: TurnId,
        /// What the sound was taken for.
        class: OverlapClass,
        /// How many sounds of each class there have been in this run, with this one.
        counts: OverlapCounts,
        /// How long the reply was still playing after the sound had begun, until it paused. Zero if it was silent all that time. What the device had taken by then comes on top. An interruption cancels the reply only when it is decided, so the reply is silent before it is cancelled.
        silent_after: Duration,
    },
    /// The turn is over and the engine is listening again, or has stopped. After an interruption, the next turn starts at once. So it does if the middle or the voice fails or times out before it is known what a sound over the reply is: the sound is then the next turn, finished or not. If the turn failed for another reason while the user was speaking, the rest of what they say is ignored until they pause. The rest of a long sound that was already judged as noise is ignored until there is a pause in it. If the microphone timed out instead, what it delivers when it comes back can start a new turn.
    TurnEnded {
        /// The turn that ended.
        turn_id: TurnId,
        /// How it ended.
        outcome: TurnOutcome,
        /// When each step of the turn happened, measured from the start of the run. `None` if nothing was recorded.
        trace: Option<TurnTrace>,
    },
    /// The voice activity detector refused audio while the user was not speaking. Reported once until it accepts audio again.
    VadFailed {
        /// The detector's error.
        error: Error,
    },
    /// The echo canceller refused audio while the user was not speaking. What was captured just then is not heard, and the canceller starts afresh. Reported once in each run until it cleans audio again.
    AecFailed {
        /// The canceller's error.
        error: Error,
    },
    /// Audio was lost while the engine was listening and the user was not speaking, because the engine was held up for longer than the capture queue lasts, or the far-end queue in a [`FullDuplexEngine`](crate::FullDuplexEngine). Speech in it was not heard.
    CaptureLost {
        /// How many samples were not heard, at [`CAPTURE_SAMPLE_RATE`](voco_audio::CAPTURE_SAMPLE_RATE): those the full queue refused and those still in it, which are dropped too.
        samples: u64,
    },
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TurnOutcome {
    /// The whole reply was played.
    Completed,
    /// The transcript had no words, so there was nothing to answer.
    NoSpeech,
    /// The user interrupted the reply. The history keeps what was heard of it. Their words are the next turn.
    Interrupted,
    /// The engine was stopped.
    Stopped,
    /// A stage failed.
    Failed {
        /// The stage that failed.
        stage: EngineStage,
        /// Its error.
        error: Error,
    },
    /// A stage kept the engine waiting for as long as its limit allows, or the reply was cut off at its longest.
    TimedOut {
        /// The stage that was waited for. For a reply that was too long, the first stage that was not done.
        stage: EngineStage,
        /// The limit that passed.
        limit: Duration,
    },
}

/// The part of the engine that ended a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EngineStage {
    /// The microphone.
    Capture,
    /// Echo cancellation, in a [`FullDuplexEngine`](crate::FullDuplexEngine).
    Aec,
    /// Voice activity detection.
    Vad,
    /// Speech to text.
    Stt,
    /// The middle, which decides what the agent says.
    Mid,
    /// Text to speech.
    Tts,
    /// The speaker.
    Playback,
}
