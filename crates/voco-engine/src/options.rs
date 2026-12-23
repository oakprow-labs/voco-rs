use std::time::Duration;

use voco_core::Error;
use voco_vad::{EndpointerConfig, HoldConfig};

const MAX_PRE_ROLL: Duration = Duration::from_secs(5);

/// Settings of a [`HalfDuplexEngine`](crate::HalfDuplexEngine).
///
/// Build one from [`Default`] and the `with_*` setters. The limits are checked every 10 ms and
/// a wait ends once it has lasted the limit or longer. None of the defaults has been measured
/// with real backends yet.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EngineOptions {
    /// When sound counts as speech and as silence.
    pub endpointer: EndpointerConfig,
    /// How long a silence must last to end the user's turn.
    pub hold: HoldConfig,
    /// Audio from before the speech began that the speech-to-text stage also gets, at most 5 s. Default 300 ms.
    pub pre_roll: Duration,
    /// Length at which an utterance is ended even if the user is still speaking. Default 60 s.
    pub max_utterance: Duration,
    /// Longest wait for audio from the microphone while the user speaks. Default 2 s.
    pub capture_limit: Duration,
    /// Longest wait for the whole transcript, which is for the speech-to-text stage to end its stream, once the user's turn is over. Words that came before the limit were reported but are not answered. A stage that starts to compute only when the turn is over needs a limit that suits the longest utterance. Default 5 s.
    pub stt_limit: Duration,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            endpointer: EndpointerConfig::default(),
            hold: HoldConfig::default(),
            pre_roll: Duration::from_millis(300),
            max_utterance: Duration::from_secs(60),
            capture_limit: Duration::from_secs(2),
            stt_limit: Duration::from_secs(5),
        }
    }
}

impl EngineOptions {
    /// Sets [`EngineOptions::endpointer`].
    pub fn with_endpointer(mut self, endpointer: EndpointerConfig) -> Self {
        self.endpointer = endpointer;
        self
    }

    /// Sets [`EngineOptions::hold`].
    pub fn with_hold(mut self, hold: HoldConfig) -> Self {
        self.hold = hold;
        self
    }

    /// Sets [`EngineOptions::pre_roll`].
    pub fn with_pre_roll(mut self, pre_roll: Duration) -> Self {
        self.pre_roll = pre_roll;
        self
    }

    /// Sets [`EngineOptions::max_utterance`].
    pub fn with_max_utterance(mut self, max_utterance: Duration) -> Self {
        self.max_utterance = max_utterance;
        self
    }

    /// Sets [`EngineOptions::capture_limit`].
    pub fn with_capture_limit(mut self, capture_limit: Duration) -> Self {
        self.capture_limit = capture_limit;
        self
    }

    /// Sets [`EngineOptions::stt_limit`].
    pub fn with_stt_limit(mut self, stt_limit: Duration) -> Self {
        self.stt_limit = stt_limit;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("longest utterance", self.max_utterance),
            ("capture limit", self.capture_limit),
            ("speech-to-text limit", self.stt_limit),
        ] {
            if value.is_zero() {
                return Err(Error::Unsupported(format!("the {name} is zero")));
            }
        }
        if self.pre_roll > MAX_PRE_ROLL {
            return Err(Error::Unsupported(format!(
                "the pre-roll {:?} is over {MAX_PRE_ROLL:?}",
                self.pre_roll
            )));
        }
        Ok(())
    }
}
