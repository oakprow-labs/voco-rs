const DEFAULT_BACKCHANNELS: [&str; 15] = [
    "mm-hm", "mm-hmm", "mhm", "mhmm", "mm", "hmm", "uh-huh", "yeah", "yep", "yes", "ok", "okay",
    "right", "sure", "aha",
];

/// What a sound made while the agent was speaking turned out to be. The classifier returns one of these once it can tell; see [`OverlapClassifier::classify`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlapClass {
    /// Not speech the agent should yield to: a cough, a click, or a sound with no words. Playback resumes.
    Noise,
    /// A short acknowledgement such as "mm-hm" or "yeah", from the configured list. Playback resumes, and no interruption is logged.
    Backchannel,
    /// The user is taking the floor. The agent's turn is cancelled and its history ends at what was heard.
    Interruption,
}

/// One observation of the user's sound while the agent's playback is paused, passed to [`Conversation::overlap`](crate::Conversation::overlap) together with its time.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlapInput {
    /// The voice activity detector heard speech start.
    SpeechStarted,
    /// The voice activity detector heard speech stop.
    SpeechStopped,
    /// The latest transcript of the overlapping speech. It replaces the previous one; it is not appended.
    Transcript {
        /// The full transcript so far.
        text: String,
    },
    /// Time has passed with nothing new. Lets a classification that depends on elapsed time, such as the resume timeout, take effect.
    Tick,
}

/// How many overlaps of each class a [`Conversation`](crate::Conversation) has decided. Read with [`Conversation::overlap_counts`](crate::Conversation::overlap_counts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OverlapCounts {
    /// Overlaps classed as [`OverlapClass::Noise`].
    pub noise: u64,
    /// Overlaps classed as [`OverlapClass::Backchannel`].
    pub backchannel: u64,
    /// Overlaps classed as [`OverlapClass::Interruption`].
    pub interruption: u64,
}

/// Thresholds for the overlap classifier. All times are in milliseconds as `u64`, unlike [`SpeculationConfig`](crate::SpeculationConfig), which uses `Duration`.
///
/// The defaults are 3 words, 500 ms of speech, a 2000 ms resume timeout and a list of 15 common acknowledgements. Build one by chaining the `with_*` methods on [`Default`]; read values back with the getters of the same name without the prefix.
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
    /// Sets the number of words at which an utterance is an interruption whatever the words are. Default 3.
    pub fn with_min_words(mut self, min_words: usize) -> Self {
        self.min_words = min_words;
        self
    }

    /// Sets how long the user must have been voiced, in milliseconds, before the overlap counts as confirmed speech. Default 500.
    pub fn with_min_speech_ms(mut self, min_speech_ms: u64) -> Self {
        self.min_speech_ms = min_speech_ms;
        self
    }

    /// Sets how long after confirmation, in milliseconds, a sound that still has no words is treated as noise and playback resumes. Default 2000.
    pub fn with_resume_timeout_ms(mut self, resume_timeout_ms: u64) -> Self {
        self.resume_timeout_ms = resume_timeout_ms;
        self
    }

    /// Replaces the backchannel list. Entries are lower-cased; when matching, only letters and digits are compared, so "Mm-hmm", "mmhmm" and "mm hmm" are one entry.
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

    /// The word count that makes an interruption.
    pub fn min_words(&self) -> usize {
        self.min_words
    }

    /// Milliseconds of speech needed to confirm the overlap.
    pub fn min_speech_ms(&self) -> u64 {
        self.min_speech_ms
    }

    /// Milliseconds after confirmation before wordless sound counts as noise.
    pub fn resume_timeout_ms(&self) -> u64 {
        self.resume_timeout_ms
    }

    /// The backchannel list, lower-cased, as stored.
    pub fn backchannels(&self) -> &[String] {
        &self.backchannels
    }
}

/// Rules that classify an overlap as noise, a backchannel or an interruption. It holds only a configuration and keeps no state: the caller supplies the measurements to [`classify`](Self::classify) (a [`Conversation`](crate::Conversation) does this from its [`OverlapInput`]s). The default uses [`OverlapConfig::default`].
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
    /// Creates a classifier from `config`.
    pub fn new(config: OverlapConfig) -> Self {
        let backchannel_keys = config.backchannels.iter().map(|word| key(word)).collect();
        Self {
            config,
            backchannel_keys,
        }
    }

    /// The configuration in use.
    pub fn config(&self) -> &OverlapConfig {
        &self.config
    }

    /// Classifies an overlap from what is known so far, or returns `None` when it cannot tell yet and playback should stay paused.
    ///
    /// - `text`: the latest transcript of the overlapping speech; empty if none. Words are compared by letters and digits only, and a word with none is dropped.
    /// - `speech_ms`: total milliseconds the user has been voiced.
    /// - `stopped`: whether the user's speech has stopped.
    /// - `since_confirmed_ms`: milliseconds since `speech_ms` reached `min_speech_ms`, or 0 if it has not.
    ///
    /// The rules apply in this order:
    ///
    /// 1. At least `min_words` words: `Interruption`.
    /// 2. Not all backchannel words (each word, or all of them joined, in the list) and confirmed (`speech_ms >= min_speech_ms`) or stopped: `Interruption`.
    /// 3. Some words, all backchannel: `Backchannel` once stopped, else `None`.
    /// 4. No words and not confirmed: `Noise` once stopped, else `None`.
    /// 5. No words and confirmed: `Noise` once `since_confirmed_ms >= resume_timeout_ms`, else `None`.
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
