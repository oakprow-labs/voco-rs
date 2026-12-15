const DEFAULT_BACKCHANNELS: [&str; 15] = [
    "mm-hm", "mm-hmm", "mhm", "mhmm", "mm", "hmm", "uh-huh", "yeah", "yep", "yes", "ok", "okay",
    "right", "sure", "aha",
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

#[derive(Clone, Debug)]
pub struct OverlapClassifier {
    config: OverlapConfig,
    backchannel_keys: Vec<String>,
}

impl Default for OverlapClassifier {
    fn default() -> Self {
        Self::new(OverlapConfig::default())
    }
}

fn key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl OverlapClassifier {
    pub fn new(config: OverlapConfig) -> Self {
        let backchannel_keys = config.backchannels.iter().map(|word| key(word)).collect();
        Self {
            config,
            backchannel_keys,
        }
    }

    pub fn config(&self) -> &OverlapConfig {
        &self.config
    }

    pub fn classify(
        &self,
        text: &str,
        speech_ms: u64,
        stopped: bool,
        since_confirmed_ms: u64,
    ) -> Option<OverlapClass> {
        let words: Vec<String> = text
            .split_whitespace()
            .map(key)
            .filter(|word| !word.is_empty())
            .collect();
        if words.len() >= self.config.min_words {
            return Some(OverlapClass::Interruption);
        }
        let confirmed = speech_ms >= self.config.min_speech_ms;
        if !self.is_backchannel(&words) && (confirmed || stopped) {
            return Some(OverlapClass::Interruption);
        }
        if !words.is_empty() {
            return stopped.then_some(OverlapClass::Backchannel);
        }
        if !confirmed {
            return stopped.then_some(OverlapClass::Noise);
        }
        (since_confirmed_ms >= self.config.resume_timeout_ms).then_some(OverlapClass::Noise)
    }

    fn is_backchannel(&self, words: &[String]) -> bool {
        let known = |word: &str| self.backchannel_keys.iter().any(|known| known == word);
        words.iter().all(|word| known(word)) || known(&words.concat())
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OverlapTracker {
    min_speech_ms: u64,
    now_ms: u64,
    voiced_ms: u64,
    segment_start_ms: Option<u64>,
    confirmed_at_ms: Option<u64>,
    text: String,
}

impl OverlapTracker {
    pub(crate) fn start(min_speech_ms: u64) -> Self {
        Self {
            min_speech_ms,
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
                }
            }
            OverlapInput::SpeechStopped => {
                self.confirmed_at_ms = self.confirmed_at();
                if let Some(start) = self.segment_start_ms.take() {
                    self.voiced_ms += self.now_ms - start;
                }
            }
            OverlapInput::Transcript { text } => self.text = text,
            OverlapInput::Tick => {}
        }
    }

    pub(crate) fn classify(&self, classifier: &OverlapClassifier) -> Option<OverlapClass> {
        let speaking = self.segment_start_ms.map_or(0, |start| self.now_ms - start);
        let since_confirmed = self.confirmed_at().map_or(0, |at| self.now_ms - at);
        classifier.classify(
            &self.text,
            self.voiced_ms + speaking,
            self.segment_start_ms.is_none(),
            since_confirmed,
        )
    }

    fn confirmed_at(&self) -> Option<u64> {
        if self.confirmed_at_ms.is_some() {
            return self.confirmed_at_ms;
        }
        let start = self.segment_start_ms?;
        let needed = self.min_speech_ms.checked_sub(self.voiced_ms)?;
        (self.now_ms - start >= needed).then_some(start + needed)
    }
}
