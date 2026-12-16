use crate::types::{Error, TextRange};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayedUpTo(pub u64);

impl PlayedUpTo {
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

#[derive(Clone, Debug, Default)]
pub struct HeardTextTracker {
    text: String,
    chunks: Vec<(u64, usize)>,
    queued: u64,
}

impl HeardTextTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_text(&mut self, delta: &str) {
        self.text.push_str(delta);
    }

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

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn queued_frames(&self) -> u64 {
        self.queued
    }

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

    pub fn clear(&mut self) {
        self.text.clear();
        self.chunks.clear();
        self.queued = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Role {
    User,
    Agent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HistoryEntry {
    pub role: Role,
    pub text: String,
    pub interrupted: bool,
}

impl HistoryEntry {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            text: text.into(),
            interrupted: false,
        }
    }

    pub fn agent(text: impl Into<String>) -> Self {
        Self {
            role: Role::Agent,
            text: text.into(),
            interrupted: false,
        }
    }

    pub fn interrupted_agent(text: impl Into<String>) -> Self {
        Self {
            role: Role::Agent,
            text: text.into(),
            interrupted: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<HistoryEntry>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.push(entry);
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
