const DEFAULT_BACKCHANNELS: [&str; 13] = [
    "mm-hm", "mhm", "mm", "hmm", "uh-huh", "yeah", "yep", "yes", "ok", "okay", "right", "sure",
    "aha",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlapClass {
    Noise,
    Backchannel,
    Interruption,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlapInput {
    SpeechStarted,
    SpeechStopped,
    Transcript { text: String },
    Tick,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OverlapCounts {
    pub noise: u64,
    pub backchannel: u64,
    pub interruption: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlapConfig {
    min_words: usize,
    min_speech_ms: u64,
    resume_timeout_ms: u64,
    backchannels: Vec<String>,
}

impl Default for OverlapConfig {
    fn default() -> Self {
        Self {
            min_words: 3,
            min_speech_ms: 500,
            resume_timeout_ms: 2_000,
            backchannels: DEFAULT_BACKCHANNELS.map(String::from).to_vec(),
        }
    }
}

impl OverlapConfig {
    pub fn with_min_words(mut self, min_words: usize) -> Self {
        self.min_words = min_words;
        self
    }

    pub fn with_min_speech_ms(mut self, min_speech_ms: u64) -> Self {
        self.min_speech_ms = min_speech_ms;
        self
    }

    pub fn with_resume_timeout_ms(mut self, resume_timeout_ms: u64) -> Self {
        self.resume_timeout_ms = resume_timeout_ms;
        self
    }

    pub fn with_backchannels<I, S>(mut self, backchannels: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.backchannels = backchannels
            .into_iter()
            .map(|word| word.as_ref().to_lowercase())
            .collect();
        self
    }

    pub fn min_words(&self) -> usize {
        self.min_words
    }

    pub fn min_speech_ms(&self) -> u64 {
        self.min_speech_ms
    }

    pub fn resume_timeout_ms(&self) -> u64 {
        self.resume_timeout_ms
    }

    pub fn backchannels(&self) -> &[String] {
        &self.backchannels
    }
}

#[derive(Clone, Debug, Default)]
pub struct OverlapClassifier {
    config: OverlapConfig,
}

impl OverlapClassifier {
    pub fn new(config: OverlapConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &OverlapConfig {
        &self.config
    }

    pub fn classify(
        &self,
        text: &str,
        speech_ms: u64,
        silence_ms: Option<u64>,
    ) -> Option<OverlapClass> {
        let words: Vec<String> = text
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect();
        let confirmed = speech_ms >= self.config.min_speech_ms;
        if words.len() >= self.config.min_words {
            return Some(OverlapClass::Interruption);
        }
        let backchannel = words
            .iter()
            .all(|word| self.config.backchannels.contains(word));
        if !backchannel && (confirmed || silence_ms.is_some()) {
            return Some(OverlapClass::Interruption);
        }
        let silence_ms = silence_ms?;
        if !words.is_empty() {
            Some(OverlapClass::Backchannel)
        } else if !confirmed || silence_ms >= self.config.resume_timeout_ms {
            Some(OverlapClass::Noise)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OverlapTracker {
    now_ms: u64,
    voiced_ms: u64,
    segment_start_ms: Option<u64>,
    stopped_at_ms: Option<u64>,
    text: String,
}

impl OverlapTracker {
    pub(crate) fn start() -> Self {
        Self {
            segment_start_ms: Some(0),
            ..Self::default()
        }
    }

    pub(crate) fn observe(&mut self, at_ms: u64, input: OverlapInput) {
        self.now_ms = self.now_ms.max(at_ms);
        match input {
            OverlapInput::SpeechStarted => {
                if self.segment_start_ms.is_none() {
                    self.segment_start_ms = Some(self.now_ms);
                    self.stopped_at_ms = None;
                }
            }
            OverlapInput::SpeechStopped => {
                if let Some(start) = self.segment_start_ms.take() {
                    self.voiced_ms = self.voiced_ms.saturating_add(self.now_ms - start);
                    self.stopped_at_ms = Some(self.now_ms);
                }
            }
            OverlapInput::Transcript { text } => self.text = text,
            OverlapInput::Tick => {}
        }
    }

    pub(crate) fn classify(&self, classifier: &OverlapClassifier) -> Option<OverlapClass> {
        let speaking = self.segment_start_ms.map_or(0, |start| self.now_ms - start);
        let silence = self.stopped_at_ms.map(|stopped| self.now_ms - stopped);
        classifier.classify(&self.text, self.voiced_ms.saturating_add(speaking), silence)
    }
}
