use std::time::Duration;

use voco_core::{Error, TextKind, TurnId, TurnTrace};

/// Something the engine reports while it runs.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EngineEvent {
    /// The user began to speak, which started a turn.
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
    /// The turn is over and the engine is listening again, or has stopped. If it failed while the user was speaking, the rest of what they say is ignored until they pause. If the microphone timed out instead, what it delivers when it comes back can start a new turn.
    TurnEnded {
        /// The turn that ended.
        turn_id: TurnId,
        /// How it ended.
        outcome: TurnOutcome,
        /// When each step of the turn happened, measured from the start of the run. `None` if nothing was recorded.
        trace: Option<TurnTrace>,
    },
    /// The voice activity detector refused audio while nobody was speaking. Reported once until it accepts audio again.
    VadFailed {
        /// The detector's error.
        error: Error,
    },
    /// Audio was lost between turns, because the engine was held up for longer than the capture queue lasts. Speech in it was not heard.
    CaptureLost {
        /// How many samples were not heard, at [`CAPTURE_SAMPLE_RATE`](voco_audio::CAPTURE_SAMPLE_RATE): those the full queue refused and those still in it, which are dropped too.
        samples: u64,
    },
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TurnOutcome {
    /// The user's turn was transcribed.
    Completed,
    /// The transcript had no words, so there was nothing to answer.
    NoSpeech,
    /// The engine was stopped.
    Stopped,
    /// A stage failed.
    Failed {
        /// The stage that failed.
        stage: EngineStage,
        /// Its error.
        error: Error,
    },
    /// A stage kept the engine waiting for as long as its limit allows.
    TimedOut {
        /// The stage that was waited for.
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
    /// Voice activity detection.
    Vad,
    /// Speech to text.
    Stt,
}
