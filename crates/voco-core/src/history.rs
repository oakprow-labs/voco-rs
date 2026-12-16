use crate::types::{Error, TextRange};

/// How much of the agent's speech has been played, in text-to-speech sample frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayedUpTo(pub u64);

impl PlayedUpTo {
    /// Converts a count of frames played by the output device into text-to-speech frames.
    ///
    /// The conversion is exact in integer arithmetic and saturates instead of overflowing.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] if either sample rate is zero.
    pub fn from_device_frames(
        device_frames: u64,
        device_rate: u32,
        tts_rate: u32,
    ) -> Result<Self, Error> {
        if device_rate == 0 || tts_rate == 0 {
            return Err(Error::Unsupported(format!(
                "cannot convert played frames from {device_rate} Hz to {tts_rate} Hz: a sample rate is zero"
            )));
        }
        let (device_rate, tts_rate) = (u64::from(device_rate), u64::from(tts_rate));
        let whole = (device_frames / device_rate).saturating_mul(tts_rate);
        let part = device_frames % device_rate * tts_rate / device_rate;
        Ok(Self(whole.saturating_add(part)))
    }
}

/// Works out how much of the agent's text the user has heard.
///
/// Text and the audio that covers it are pushed as they are produced; given how much audio has played, [`HeardTextTracker::heard_text`] returns the text up to the last fully played chunk.
#[derive(Clone, Debug, Default)]
pub struct HeardTextTracker {
    text: String,
    chunks: Vec<(u64, usize)>,
    queued: u64,
}

impl HeardTextTracker {
    /// Creates an empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends text produced by the agent.
    pub fn push_text(&mut self, delta: &str) {
        self.text.push_str(delta);
    }

    /// Queues `frames` of audio that speak the text up to `covers_text_range.end`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Backend`] if the range is reversed, extends past the known text, does not fall on character boundaries, or ends before the previous chunk's end.
    pub fn push_audio(&mut self, frames: usize, covers_text_range: TextRange) -> Result<(), Error> {
        let TextRange { start, end } = covers_text_range;
        let last_end = self.chunks.last().map_or(0, |&(_, end)| end);
        if start > end
            || end > self.text.len()
            || !self.text.is_char_boundary(start)
            || !self.text.is_char_boundary(end)
            || end < last_end
        {
            return Err(Error::Backend(format!(
                "audio covers text {start}..{end}, but {} bytes are known and the last chunk ended at {last_end}",
                self.text.len()
            )));
        }
        self.queued += frames as u64;
        self.chunks.push((self.queued, end));
        Ok(())
    }

    /// Returns all the text pushed so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the total frames of audio queued so far.
    pub fn queued_frames(&self) -> u64 {
        self.queued
    }

    /// Returns the text covered by audio that has played completely, up to `played`.
    ///
    /// A chunk that is only partly played does not count.
    pub fn heard_text(&self, played: PlayedUpTo) -> &str {
        if played.0 == 0 {
            return "";
        }
        let heard = self
            .chunks
            .partition_point(|&(ends_at, _)| ends_at <= played.0);
        let end = heard.checked_sub(1).map_or(0, |last| self.chunks[last].1);
        &self.text[..end]
    }

    /// Forgets all text and audio, ready for the next agent turn.
    pub fn clear(&mut self) {
        self.text.clear();
        self.chunks.clear();
        self.queued = 0;
    }
}

/// Who said an entry in the conversation history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Role {
    /// The person talking to the agent.
    User,
    /// The agent.
    Agent,
}

/// One utterance in the conversation history.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HistoryEntry {
    /// Who said it.
    pub role: Role,
    /// What was said.
    pub text: String,
    /// Whether the user cut the agent off before it finished.
    pub interrupted: bool,
}

impl HistoryEntry {
    /// Creates an entry for something the user said.
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            text: text.into(),
            interrupted: false,
        }
    }

    /// Creates an entry for something the agent said in full.
    pub fn agent(text: impl Into<String>) -> Self {
        Self {
            role: Role::Agent,
            text: text.into(),
            interrupted: false,
        }
    }

    /// Creates an entry for an agent reply the user interrupted.
    pub fn interrupted_agent(text: impl Into<String>) -> Self {
        Self {
            role: Role::Agent,
            text: text.into(),
            interrupted: true,
        }
    }
}

/// The ordered record of a conversation's utterances.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<HistoryEntry>,
}

impl History {
    /// Creates an empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an entry.
    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.push(entry);
    }

    /// Returns the entries, oldest first.
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Returns the number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether the history has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
