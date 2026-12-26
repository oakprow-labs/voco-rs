use std::time::Duration;

use voco_core::{ChunkerConfig, Error, OverlapConfig};
use voco_vad::{EndpointerConfig, HoldConfig};

const MAX_PRE_ROLL: Duration = Duration::from_secs(5);

/// Settings of a [`HalfDuplexEngine`](crate::HalfDuplexEngine) or a
/// [`FullDuplexEngine`](crate::FullDuplexEngine).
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
    /// How the reply is cut into phrases for the text-to-speech stage.
    pub chunker: ChunkerConfig,
    /// What a sound over the reply is taken for in a [`FullDuplexEngine`](crate::FullDuplexEngine). Its times count from the moment the reply pauses, which is when the endpointer has confirmed the sound, not from its beginning.
    pub overlap: OverlapConfig,
    /// Audio from before the speech began that the speech-to-text stage also gets, at most 5 s. Default 300 ms.
    pub pre_roll: Duration,
    /// Length at which an utterance is ended even if the user is still speaking. Default 60 s.
    pub max_utterance: Duration,
    /// Length at which a reply is cut off, from the request to the middle to the last audio played. It ends a middle or a voice that never stops. Default 5 min.
    pub max_reply: Duration,
    /// How long the microphone of a [`HalfDuplexEngine`](crate::HalfDuplexEngine) stays ignored after a reply has played, so that the end of it is not heard as speech. Default 200 ms.
    pub listen_delay: Duration,
    /// Longest wait for audio from the microphone while the user speaks. Default 2 s.
    pub capture_limit: Duration,
    /// Longest wait for the whole transcript, which is for the speech-to-text stage to end its stream, once the user's turn is over. Words that came before the limit were reported but are not answered. A stage that starts to compute only when the turn is over needs a limit that suits the longest utterance. Default 5 s.
    pub stt_limit: Duration,
    /// Longest wait for the whole transcript of a sound over the reply in a [`FullDuplexEngine`](crate::FullDuplexEngine), once the endpointer has reported the end of the sound or the engine has stopped listening to it. Default 500 ms. The reply stands still for that long. A short sound, under the minimum speech of [`EngineOptions::overlap`] (500 ms from the pause of the reply on by default), is taken for noise if it has no words by then. A longer sound without words may hold the reply for longer: until the resume timeout has passed too, 2.5 s after the pause by default.
    pub overlap_stt_limit: Duration,
    /// Longest wait for the next text of the reply. Default 15 s.
    pub mid_limit: Duration,
    /// Longest wait for the next audio once the whole reply has been sent, or while the stage takes no more text. Default 10 s.
    pub tts_limit: Duration,
    /// Longest wait for the speaker to take queued audio. Default 2 s. A reply whose audio something else flushed ends at this limit too.
    pub playback_limit: Duration,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            endpointer: EndpointerConfig::default(),
            hold: HoldConfig::default(),
            chunker: ChunkerConfig::default(),
            overlap: OverlapConfig::default(),
            pre_roll: Duration::from_millis(300),
            max_utterance: Duration::from_secs(60),
            max_reply: Duration::from_secs(300),
            listen_delay: Duration::from_millis(200),
            capture_limit: Duration::from_secs(2),
            stt_limit: Duration::from_secs(5),
            overlap_stt_limit: Duration::from_millis(500),
            mid_limit: Duration::from_secs(15),
            tts_limit: Duration::from_secs(10),
            playback_limit: Duration::from_secs(2),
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

    /// Sets [`EngineOptions::chunker`].
    pub fn with_chunker(mut self, chunker: ChunkerConfig) -> Self {
        self.chunker = chunker;
        self
    }

    /// Sets [`EngineOptions::overlap`].
    pub fn with_overlap(mut self, overlap: OverlapConfig) -> Self {
        self.overlap = overlap;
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

    /// Sets [`EngineOptions::max_reply`].
    pub fn with_max_reply(mut self, max_reply: Duration) -> Self {
        self.max_reply = max_reply;
        self
    }

    /// Sets [`EngineOptions::listen_delay`].
    pub fn with_listen_delay(mut self, listen_delay: Duration) -> Self {
        self.listen_delay = listen_delay;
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

    /// Sets [`EngineOptions::overlap_stt_limit`].
    pub fn with_overlap_stt_limit(mut self, overlap_stt_limit: Duration) -> Self {
        self.overlap_stt_limit = overlap_stt_limit;
        self
    }

    /// Sets [`EngineOptions::mid_limit`].
    pub fn with_mid_limit(mut self, mid_limit: Duration) -> Self {
        self.mid_limit = mid_limit;
        self
    }

    /// Sets [`EngineOptions::tts_limit`].
    pub fn with_tts_limit(mut self, tts_limit: Duration) -> Self {
        self.tts_limit = tts_limit;
        self
    }

    /// Sets [`EngineOptions::playback_limit`].
    pub fn with_playback_limit(mut self, playback_limit: Duration) -> Self {
        self.playback_limit = playback_limit;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("longest utterance", self.max_utterance),
            ("longest reply", self.max_reply),
            ("capture limit", self.capture_limit),
            ("speech-to-text limit", self.stt_limit),
            ("speech-to-text limit over a reply", self.overlap_stt_limit),
            ("middle limit", self.mid_limit),
            ("text-to-speech limit", self.tts_limit),
            ("playback limit", self.playback_limit),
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
