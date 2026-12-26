use std::time::Duration;

use tokio::time::Instant;
use voco_audio::PlaybackBuffer;
use voco_core::{OverlapConfig, OverlapInput};

use crate::EngineOptions;
use crate::hearing::Hearing;

/// The settings that the conversation gets. It never reaches a timeout of `u64::MAX`, not even
/// where [`Overlap::report`] ends every wait.
pub(crate) fn for_conversation(config: &OverlapConfig) -> OverlapConfig {
    let timeout = config.resume_timeout_ms().min(u64::MAX / 2);
    config.clone().with_resume_timeout_ms(timeout)
}

/// Keeps playback paused until it is dropped.
pub(crate) struct Pause(PlaybackBuffer);

impl Pause {
    pub(crate) fn new(playback: PlaybackBuffer) -> Self {
        playback.pause();
        Self(playback)
    }
}

impl Drop for Pause {
    fn drop(&mut self) {
        self.0.resume();
    }
}

/// A sound over the agent's reply, which stays paused until it is decided what the sound is.
///
/// If it has waited for the transcript of the user's turn, its audio comes faster than it was
/// spoken. Every wait then ends as if the user spoke from the pause on, so that the
/// speech-to-text stage has the same time as for any other sound.
pub(crate) struct Overlap {
    /// Its audio is closed once the sound has stopped.
    pub(crate) hearing: Hearing,
    pub(crate) paused_at: Instant,
    /// For how long the reply was heard after the sound had begun, without its silences, until
    /// it paused for this sound.
    pub(crate) silent_after: Duration,
    /// Stream time of the pause.
    from: Duration,
    /// How long after the pause the sound was last heard.
    lasted: Duration,
    _pause: Pause,
}

impl Overlap {
    /// Follows the sound that `hearing` gets, from stream time `from` on, which is now.
    pub(crate) fn new(
        hearing: Hearing,
        pause: Pause,
        silent_after: Duration,
        from: Duration,
        now: Instant,
    ) -> Self {
        Self {
            hearing,
            paused_at: now,
            silent_after,
            from,
            lasted: Duration::ZERO,
            _pause: pause,
        }
    }

    /// Notes that at stream time `heard`, which is now, the sound was last heard `silence` ago.
    /// If it has stopped, its hearing knows since when. One that nothing explains for as long as
    /// `config` allows is not listened to any longer. That time runs on in the silence.
    pub(crate) fn heard(
        &mut self,
        heard: Duration,
        silence: Duration,
        config: &OverlapConfig,
        now: Instant,
    ) {
        let since = heard.saturating_sub(self.from);
        self.lasted = since.saturating_sub(silence);
        let longest = config
            .min_speech_ms()
            .saturating_add(config.resume_timeout_ms());
        let stopped = self.hearing.silence_from.is_some();
        if stopped || millis(since) >= longest {
            self.hearing.close(now.max(self.paused_at + since));
            self.hearing.unheard = !stopped;
        }
    }

    /// Goes on with playback, and gives what was heard as the beginning of a turn, which is not
    /// over though the audio of the run may be closed.
    pub(crate) fn into_hearing(mut self) -> Hearing {
        self.hearing.closed_at = None;
        self.hearing
    }

    /// Whether audio up to stream time `until` may be listened to at `now`. What follows this
    /// sound may be the next one, which ends the wait for the transcript of this one.
    pub(crate) fn admits(&self, until: Duration, now: Instant) -> bool {
        self.hearing.closed_at.is_none() || until.saturating_sub(self.from) <= now - self.paused_at
    }

    /// What the conversation has to know at `now`, with the time since the pause.
    ///
    /// The stop is held back until the transcript is complete or its limit has passed, and time
    /// stands still where the sound was last heard: it would count as speech. `last_call` ends
    /// the wait at once.
    ///
    /// Speech that has waited is all there at once. It counts as far as `min_speech_ms`, so that
    /// words can interrupt, and beyond that only as time goes by: the resume timeout would be over
    /// before the stage has read any of it.
    pub(crate) fn report(
        &self,
        options: &EngineOptions,
        now: Instant,
        last_call: bool,
    ) -> Vec<(u64, OverlapInput)> {
        let complete = self.hearing.is_complete();
        let mut text = self.hearing.text();
        if !complete && begins_backchannel(&text, &options.overlap) {
            text.clear();
        }
        let elapsed = millis(now - self.paused_at);
        let at_once = if text.is_empty() {
            0
        } else {
            options.overlap.min_speech_ms()
        };
        let at = millis(self.lasted).min(elapsed.max(at_once));
        let mut report = vec![(at, OverlapInput::Transcript { text })];
        let no_more_words = complete || last_call;
        if let Some(closed_at) = self.hearing.closed_at
            && (no_more_words || now - closed_at >= options.overlap_stt_limit)
        {
            report.push((at, OverlapInput::SpeechStopped));
            let waited = if no_more_words { u64::MAX } else { elapsed };
            report.push((waited, OverlapInput::Tick));
        }
        report
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The letters and digits of `text` in lower case, which is what the classifier compares.
fn key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `text` is no backchannel yet but may be the beginning of one.
fn begins_backchannel(text: &str, config: &OverlapConfig) -> bool {
    let listed: Vec<_> = config
        .backchannels()
        .iter()
        .map(|entry| key(entry))
        .collect();
    let is_listed = |word: &String| listed.contains(word);
    let begins = |part: &String| listed.iter().any(|entry| entry.starts_with(part));

    let mut words: Vec<_> = text.split_whitespace().map(key).collect();
    words.retain(|word| !word.is_empty());
    let whole = words.concat();
    if words.len() >= config.min_words() || is_listed(&whole) || words.iter().all(is_listed) {
        return false;
    }
    begins(&whole)
        || words
            .split_last()
            .is_some_and(|(last, rest)| rest.iter().all(is_listed) && begins(last))
}
