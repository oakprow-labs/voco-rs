use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
/// Errors from end-of-turn configuration and models.
pub enum TurnEndError {
    /// A [`HoldConfig`] value was rejected; the text says which and why.
    InvalidConfig(String),
    /// An audio window was longer than the model reads.
    InvalidWindow {
        /// The most samples the model reads.
        max: usize,
        /// The number of samples that were passed.
        got: usize,
    },
    /// The model backend failed; the text is its own description.
    Backend(String),
}

impl fmt::Display for TurnEndError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid configuration: {reason}"),
            Self::InvalidWindow { max, got } => {
                write!(f, "audio window has {got} samples, at most {max} allowed")
            }
            Self::Backend(reason) => write!(f, "backend error: {reason}"),
        }
    }
}

impl std::error::Error for TurnEndError {}

/// An audio model that estimates whether the speaker has finished their turn.
///
/// The trait is synchronous and object safe.
pub trait TurnEndModel {
    /// Sample rate in hertz of the audio the model reads.
    fn sample_rate(&self) -> u32;
    /// The most samples of audio the model reads.
    fn window_len(&self) -> usize;
    /// Returns the probability, from 0.0 to 1.0, that the turn is complete.
    ///
    /// `audio` holds at most [`TurnEndModel::window_len`] samples at the model's sample rate.
    ///
    /// # Errors
    ///
    /// Returns [`TurnEndError::InvalidWindow`] when `audio` is too long, or
    /// [`TurnEndError::Backend`] when inference fails.
    fn predict(&mut self, audio: &[f32]) -> Result<f32, TurnEndError>;
}

/// Asks `model` for a completion probability on the last [`TurnEndModel::window_len`]
/// samples of `audio` (all of them when shorter).
///
/// Returns `None` when the model errors or returns NaN or a value outside 0.0 to 1.0,
/// so a caller can fall back to the text cue.
pub fn predict_completion(model: &mut dyn TurnEndModel, audio: &[f32]) -> Option<f32> {
    let start = audio.len().saturating_sub(model.window_len());
    model
        .predict(&audio[start..])
        .ok()
        .filter(|p| (0.0..=1.0).contains(p))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
/// What the end of a transcript suggests about whether the speaker is done.
pub enum TextCue {
    /// The text ends a sentence, so the turn looks finished.
    Complete,
    /// The text ends mid-thought, so the speaker is probably continuing.
    Incomplete,
    /// The text gives no clear signal either way.
    Neutral,
}

const CLOSERS: &[char] = &[
    '"', '\'', ')', ']', '}', '”', '’', '»', '」', '』', '）', '】', '》', '〉',
];
const TERMINAL: &[char] = &[
    '.', '!', '?', '。', '｡', '！', '？', '؟', '।', '‼', '⁇', '⁈', '⁉',
];
const MID_CLAUSE: &[char] = &[',', '，', '、', '،', ';', '；', ':', '：'];
const ELLIPSES: &[&str] = &["...", "…", "⋯"];
const CONJUNCTIONS: &[&str] = &[
    "and", "or", "but", "nor", "because", "although", "unless", "if", "whereas",
];

/// Reads the end of `tail` for a completion cue.
///
/// Trailing white space and closing quotes or brackets are ignored. An ellipsis, or a
/// comma, semicolon or colon, gives [`TextCue::Incomplete`]; so does a last word that
/// is a conjunction such as "and" or "but". Sentence-ending punctuation (full stop,
/// question or exclamation mark, including the CJK, Arabic and Devanagari forms) gives
/// [`TextCue::Complete`]. Anything else is [`TextCue::Neutral`].
pub fn text_cue(tail: &str) -> TextCue {
    let text = tail.trim_end().trim_end_matches(CLOSERS);
    if ELLIPSES.iter().any(|e| text.ends_with(e)) {
        return TextCue::Incomplete;
    }
    if text.ends_with(TERMINAL) {
        return TextCue::Complete;
    }
    if text.ends_with(MID_CLAUSE) {
        return TextCue::Incomplete;
    }
    let last_word = text.rsplit(char::is_whitespace).next().unwrap_or_default();
    if CONJUNCTIONS
        .iter()
        .any(|c| c.eq_ignore_ascii_case(last_word))
    {
        return TextCue::Incomplete;
    }
    TextCue::Neutral
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
/// Hold times and probability thresholds for a [`TurnEndDetector`].
///
/// A hold is how long silence must last before the turn is ended. Defaults: base 600 ms,
/// shortened 200 ms, extended 3 s, safety timeout 5 s, both thresholds 0.5. Holds must
/// satisfy shortened <= base <= extended, the safety timeout must be at least the
/// shortened hold, and `incomplete_threshold <= complete_threshold`; [`TurnEndDetector::new`]
/// checks this.
pub struct HoldConfig {
    base_hold: Duration,
    shortened_hold: Duration,
    extended_hold: Duration,
    safety_timeout: Duration,
    complete_threshold: f32,
    incomplete_threshold: f32,
}

impl Default for HoldConfig {
    fn default() -> Self {
        Self {
            base_hold: Duration::from_millis(600),
            shortened_hold: Duration::from_millis(200),
            extended_hold: Duration::from_millis(3_000),
            safety_timeout: Duration::from_millis(5_000),
            complete_threshold: 0.5,
            incomplete_threshold: 0.5,
        }
    }
}

impl HoldConfig {
    /// Sets the hold used when nothing says whether the turn is complete.
    pub fn with_base_hold(mut self, hold: Duration) -> Self {
        self.base_hold = hold;
        self
    }

    /// Sets the hold used when the turn looks complete.
    pub fn with_shortened_hold(mut self, hold: Duration) -> Self {
        self.shortened_hold = hold;
        self
    }

    /// Sets the hold used when the turn looks unfinished.
    pub fn with_extended_hold(mut self, hold: Duration) -> Self {
        self.extended_hold = hold;
        self
    }

    /// Sets the cap applied to every hold.
    pub fn with_safety_timeout(mut self, timeout: Duration) -> Self {
        self.safety_timeout = timeout;
        self
    }

    /// Sets the probability above which (strictly) the turn counts as complete.
    pub fn with_complete_threshold(mut self, threshold: f32) -> Self {
        self.complete_threshold = threshold;
        self
    }

    /// Sets the probability at or below which the turn counts as incomplete.
    pub fn with_incomplete_threshold(mut self, threshold: f32) -> Self {
        self.incomplete_threshold = threshold;
        self
    }

    /// The hold used when nothing says whether the turn is complete.
    pub fn base_hold(&self) -> Duration {
        self.base_hold
    }

    /// The hold used when the turn looks complete.
    pub fn shortened_hold(&self) -> Duration {
        self.shortened_hold
    }

    /// The hold used when the turn looks unfinished.
    pub fn extended_hold(&self) -> Duration {
        self.extended_hold
    }

    /// The cap applied to every hold.
    pub fn safety_timeout(&self) -> Duration {
        self.safety_timeout
    }

    /// The probability above which (strictly) the turn counts as complete.
    pub fn complete_threshold(&self) -> f32 {
        self.complete_threshold
    }

    /// The probability at or below which the turn counts as incomplete.
    pub fn incomplete_threshold(&self) -> f32 {
        self.incomplete_threshold
    }

    fn validate(&self) -> Result<(), TurnEndError> {
        for (name, t) in [
            ("complete threshold", self.complete_threshold),
            ("incomplete threshold", self.incomplete_threshold),
        ] {
            if !(0.0..=1.0).contains(&t) {
                return Err(invalid(format!("{name} {t} is outside 0.0 to 1.0")));
            }
        }
        if self.incomplete_threshold > self.complete_threshold {
            return Err(invalid(
                "incomplete threshold is above the complete threshold".into(),
            ));
        }
        if !(self.shortened_hold <= self.base_hold && self.base_hold <= self.extended_hold) {
            return Err(invalid(
                "holds must be ordered shortened <= base <= extended".into(),
            ));
        }
        if self.safety_timeout < self.shortened_hold {
            return Err(invalid(
                "safety timeout is shorter than the shortened hold".into(),
            ));
        }
        Ok(())
    }
}

fn invalid(reason: String) -> TurnEndError {
    TurnEndError::InvalidConfig(reason)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
/// The outcome of [`TurnEndDetector::decide`].
pub enum TurnEndDecision {
    /// The silence is still shorter than the hold.
    #[non_exhaustive]
    Wait {
        /// How much longer the silence must last; never zero.
        remaining: Duration,
    },
    /// The silence has reached the hold, so the turn is over.
    EndOfTurn,
}

impl TurnEndDecision {
    /// The time left to wait for [`TurnEndDecision::Wait`], and `None` for
    /// [`TurnEndDecision::EndOfTurn`].
    pub fn remaining(&self) -> Option<Duration> {
        match self {
            Self::Wait { remaining } => Some(*remaining),
            Self::EndOfTurn => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
/// Decides when silence after speech ends a turn, from the transcript tail and an
/// optional model probability.
///
/// It is pure: the caller supplies the silence time, measured from the start of the
/// silent run (the `at` of [`VadEvent::SpeechStopped`](crate::VadEvent::SpeechStopped)).
pub struct TurnEndDetector {
    config: HoldConfig,
}

impl TurnEndDetector {
    /// Creates a detector from a validated configuration.
    ///
    /// # Errors
    ///
    /// Returns [`TurnEndError::InvalidConfig`] when a threshold is NaN or outside 0.0 to
    /// 1.0, the incomplete threshold is above the complete one, the holds are not
    /// ordered shortened <= base <= extended, or the safety timeout is below the shortened
    /// hold. Equal values are allowed.
    pub fn new(config: HoldConfig) -> Result<Self, TurnEndError> {
        config.validate()?;
        Ok(Self { config })
    }

    /// The configuration in use.
    pub fn config(&self) -> &HoldConfig {
        &self.config
    }

    /// The silence needed to end the turn, given the transcript `tail` and an optional model `probability`.
    ///
    /// A valid probability above the complete threshold gives the shortened hold; one at or
    /// below the incomplete threshold gives the extended hold. Otherwise (between them,
    /// absent, NaN or out of range) [`text_cue`] decides: complete is shortened, incomplete is
    /// extended, neutral is the base hold. The result never exceeds the safety timeout.
    pub fn hold(&self, tail: &str, probability: Option<f32>) -> Duration {
        let c = &self.config;
        let cue = match probability.filter(|p| (0.0..=1.0).contains(p)) {
            Some(p) if p > c.complete_threshold => TextCue::Complete,
            Some(p) if p <= c.incomplete_threshold => TextCue::Incomplete,
            _ => text_cue(tail),
        };
        let hold = match cue {
            TextCue::Complete => c.shortened_hold,
            TextCue::Incomplete => c.extended_hold,
            TextCue::Neutral => c.base_hold,
        };
        hold.min(c.safety_timeout)
    }

    /// Compares `silence` with [`TurnEndDetector::hold`].
    ///
    /// Returns [`TurnEndDecision::EndOfTurn`] when `silence >= hold` (exactly at the hold
    /// ends the turn), and otherwise [`TurnEndDecision::Wait`] with the time left.
    pub fn decide(
        &self,
        tail: &str,
        probability: Option<f32>,
        silence: Duration,
    ) -> TurnEndDecision {
        let hold = self.hold(tail, probability);
        if silence >= hold {
            TurnEndDecision::EndOfTurn
        } else {
            TurnEndDecision::Wait {
                remaining: hold - silence,
            }
        }
    }
}
