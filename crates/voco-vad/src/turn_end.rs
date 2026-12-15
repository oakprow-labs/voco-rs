use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnEndError {
    InvalidConfig(String),
    InvalidWindow { max: usize, got: usize },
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

pub trait TurnEndModel {
    fn sample_rate(&self) -> u32;
    fn window_len(&self) -> usize;
    fn predict(&mut self, audio: &[f32]) -> Result<f32, TurnEndError>;
}

pub fn predict_completion(model: &mut dyn TurnEndModel, audio: &[f32]) -> Option<f32> {
    let start = audio.len().saturating_sub(model.window_len());
    model
        .predict(&audio[start..])
        .ok()
        .filter(|p| (0.0..=1.0).contains(p))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextCue {
    Complete,
    Incomplete,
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
    pub fn with_base_hold(mut self, hold: Duration) -> Self {
        self.base_hold = hold;
        self
    }

    pub fn with_shortened_hold(mut self, hold: Duration) -> Self {
        self.shortened_hold = hold;
        self
    }

    pub fn with_extended_hold(mut self, hold: Duration) -> Self {
        self.extended_hold = hold;
        self
    }

    pub fn with_safety_timeout(mut self, timeout: Duration) -> Self {
        self.safety_timeout = timeout;
        self
    }

    pub fn with_complete_threshold(mut self, threshold: f32) -> Self {
        self.complete_threshold = threshold;
        self
    }

    pub fn with_incomplete_threshold(mut self, threshold: f32) -> Self {
        self.incomplete_threshold = threshold;
        self
    }

    pub fn base_hold(&self) -> Duration {
        self.base_hold
    }

    pub fn shortened_hold(&self) -> Duration {
        self.shortened_hold
    }

    pub fn extended_hold(&self) -> Duration {
        self.extended_hold
    }

    pub fn safety_timeout(&self) -> Duration {
        self.safety_timeout
    }

    pub fn complete_threshold(&self) -> f32 {
        self.complete_threshold
    }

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
pub enum TurnEndDecision {
    #[non_exhaustive]
    Wait {
        remaining: Duration,
    },
    EndOfTurn,
}

impl TurnEndDecision {
    pub fn remaining(&self) -> Option<Duration> {
        match self {
            Self::Wait { remaining } => Some(*remaining),
            Self::EndOfTurn => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnEndDetector {
    config: HoldConfig,
}

impl TurnEndDetector {
    pub fn new(config: HoldConfig) -> Result<Self, TurnEndError> {
        config.validate()?;
        Ok(Self { config })
    }

    pub fn config(&self) -> &HoldConfig {
        &self.config
    }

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
