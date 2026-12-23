use std::mem;
use std::time::Duration;

use crate::types::{
    Capabilities, Error, MidInput, MidOutput, SpecId, SttEvent, TextKind, TtsInput, TtsOutput,
};

/// Settings for speculative generation: starting the mid (LLM) on a stable partial transcript before the user has finished, then promoting the result if the final transcript matches.
///
/// Speculation runs only when `enabled` is true and the mid reports `can_speculate`. A turn may run several speculations: each time the stable text changes, the running one is discarded and a new one may start, up to `max_retries` per turn. Durations are measured on the caller's clock, the same one it passes as `at` to [`Speculator::observe`].
///
/// [`Default`] gives speculation off with the thresholds of spec section 3.4. Each field has a setter of the same name that takes and returns `self`, so a config is built by chaining.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SpeculationConfig {
    /// Master switch. Default `false`. Even when `true`, nothing starts unless the mid supports speculation (see [`Speculator::is_active`]).
    pub enabled: bool,
    /// Fewest white-space separated words the stable part of the transcript must hold before a speculation may start. Default 2. The check is `>=`.
    pub min_stable_words: usize,
    /// Pause after `SpeechStopped` that counts as the user having paused. Default 200 ms. The silence is measured up to the time given to `tick` or `observe`, and the check is `>=`, so a pause of exactly this length qualifies.
    pub min_silence: Duration,
    /// End-of-turn probability from an `EndOfTurnHint` that counts as the user having paused, as an alternative to `min_silence`. Default 0.5. The check is `>=`.
    pub min_end_of_turn_p: f32,
    /// Longest time since the first event of the turn in which a speculation may still start. Default 10 s. The check is `<=`, so a speculation at exactly this age still starts; a running one is not cut off.
    pub max_speech_duration: Duration,
    /// Most speculations that may start in one turn, counting the first. Default 3, so after three discards the turn waits for its final transcript. Despite the name, it caps starts, not only restarts.
    pub max_retries: u32,
    /// Largest normalised edit distance at which the final transcript still matches the speculated text, so the speculation is promoted. The distance is the Levenshtein distance over the normalised characters divided by the length of the longer text, so 0.0 means identical and 1.0 means anything matches. Default 0.0 (exact match after normalisation); the check is `<=`.
    pub max_edit_distance: f32,
    /// Let TTS speak a speculation's text into a private audio buffer while it runs, so that a promotion can release audio that already exists. Default `false`. Every discarded speculation then wastes the audio it produced as well as its tokens; see [`SpeculationStats::wasted_audio`]. Has no effect unless `enabled` is set and the mid can speculate.
    pub speculative_tts: bool,
    /// Longest audio the private buffer of one speculation may hold. Default 10 s. A frame that would take the buffer past it is refused, so a frame that ends exactly at the cap fits (the check is `<=`). See [`TtsRoute::Full`].
    pub speculative_audio_cap: Duration,
}

impl Default for SpeculationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            min_stable_words: 2,
            min_silence: Duration::from_millis(200),
            min_end_of_turn_p: 0.5,
            max_speech_duration: Duration::from_secs(10),
            max_retries: 3,
            max_edit_distance: 0.0,
            speculative_tts: false,
            speculative_audio_cap: Duration::from_secs(10),
        }
    }
}

impl SpeculationConfig {
    /// Sets [`enabled`](Self::enabled).
    pub fn enabled(mut self, value: bool) -> Self {
        self.enabled = value;
        self
    }
    /// Sets [`min_stable_words`](Self::min_stable_words).
    pub fn min_stable_words(mut self, value: usize) -> Self {
        self.min_stable_words = value;
        self
    }
    /// Sets [`min_silence`](Self::min_silence).
    pub fn min_silence(mut self, value: Duration) -> Self {
        self.min_silence = value;
        self
    }
    /// Sets [`min_end_of_turn_p`](Self::min_end_of_turn_p).
    pub fn min_end_of_turn_p(mut self, value: f32) -> Self {
        self.min_end_of_turn_p = value;
        self
    }
    /// Sets [`max_speech_duration`](Self::max_speech_duration).
    pub fn max_speech_duration(mut self, value: Duration) -> Self {
        self.max_speech_duration = value;
        self
    }
    /// Sets [`max_retries`](Self::max_retries).
    pub fn max_retries(mut self, value: u32) -> Self {
        self.max_retries = value;
        self
    }
    /// Sets [`max_edit_distance`](Self::max_edit_distance).
    pub fn max_edit_distance(mut self, value: f32) -> Self {
        self.max_edit_distance = value;
        self
    }
    /// Sets [`speculative_tts`](Self::speculative_tts).
    pub fn speculative_tts(mut self, value: bool) -> Self {
        self.speculative_tts = value;
        self
    }
    /// Sets [`speculative_audio_cap`](Self::speculative_audio_cap).
    pub fn speculative_audio_cap(mut self, value: Duration) -> Self {
        self.speculative_audio_cap = value;
        self
    }
}

/// Counters for the speculations of a [`Speculator`], summed over all turns it has seen. Read them with [`Speculator::stats`]; the cost of speculation is `wasted_tokens`, its benefit is `saved`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpeculationStats {
    /// Speculations started.
    pub started: u64,
    /// Speculations started after the first one in the same turn, so a subset of `started`.
    pub retries: u64,
    /// Speculations promoted because the final transcript matched.
    pub hits: u64,
    /// Speculations thrown away: the user resumed, the stable text changed or was revised, the final transcript did not match, or the speculation was unusable.
    pub discards: u64,
    /// Output tokens spent on discarded speculations. Per speculation it is the larger of the text deltas received and the output tokens the mid reported when it finished.
    pub wasted_tokens: u64,
    /// Time between the start of each promoted speculation and the end of the turn, summed over hits. It is the head start that speculation gave, not a measured latency gain.
    pub saved: Duration,
    /// Samples of speculative audio that were generated and never played: everything a discarded speculation produced (including the frame refused for lack of room), and the buffer of a promoted speculation that overflowed. Always 0 with `speculative_tts` off.
    pub wasted_audio_samples: u64,
    /// The same audio as a duration, summed frame by frame from each frame's sample count and rate.
    pub wasted_audio: Duration,
}

impl SpeculationStats {
    fn waste_audio(&mut self, flight: &Flight) {
        self.wasted_audio_samples += flight.audio_samples;
        self.wasted_audio += flight.audio_time;
    }

    pub(crate) fn add(&mut self, other: SpeculationStats) {
        self.started += other.started;
        self.retries += other.retries;
        self.hits += other.hits;
        self.discards += other.discards;
        self.wasted_tokens += other.wasted_tokens;
        self.saved += other.saved;
        self.wasted_audio_samples += other.wasted_audio_samples;
        self.wasted_audio += other.wasted_audio;
    }
}

/// A step that a [`Speculator`] asks its caller to take. Returned by [`Speculator::observe`] and [`Speculator::tick`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpeculationAction {
    /// Start a speculation on `text`, the stable part of the transcript. The caller picks a fresh [`SpecId`] and calls [`Speculator::start`] with it, which returns the request for the mid.
    Start {
        /// The stable text to speculate on.
        text: String,
    },
    /// The speculation with this id is stale: cancel its mid request (and its private TTS request, with `speculative_tts`) and ignore its output. The speculator has already dropped it and counted the discard.
    Discard(SpecId),
}

/// What to do with one output of the private TTS request, returned by [`Speculator::tts_output`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TtsRoute {
    /// Kept in the private buffer. Nothing is played yet.
    Held,
    /// The private buffer is full (or was): the output was not kept, and the speculation can no longer hand over its audio. The caller should cancel the private TTS request. If the speculation is promoted, its text goes to a fresh TTS request instead (see [`PromotedTts::continues`]).
    Full,
    /// The speculation was promoted: play this output now.
    Pass(TtsOutput),
    /// Not the output of a speculation this speaker is waiting on, or speculative TTS is off: drop it.
    Ignored,
}

/// The audio side of a promotion, taken with [`Speculator::take_promoted_tts`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PromotedTts {
    /// Buffered outputs of the private TTS request, in the order they arrived: play them first.
    pub audio: Vec<TtsOutput>,
    /// `true` when the private TTS request goes on as the turn's TTS request: later text from [`Speculator::mid_output`] and later audio through [`Speculator::tts_output`] continue it. `false` when the buffer had overflowed: `audio` is empty and the `tts` of the promotion holds all the text for a fresh TTS request.
    pub continues: bool,
}

/// How a turn's speculation ended, returned by [`Speculator::end_of_turn`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SpeculationOutcome {
    /// The final transcript matched the speculation, which is now the turn's answer.
    Promote {
        /// The promoted speculation.
        spec_id: SpecId,
        /// Text to send to TTS now: every delta buffered so far, then a `Flush` if the mid had already finished. If it had not, the rest comes through [`Speculator::mid_output`] as it arrives.
        tts: Vec<TtsInput>,
    },
    /// No usable speculation matched: send `input` to the mid as the turn's request.
    Restart {
        /// The speculation to cancel, if one was in flight but did not match or was unusable: cancel its mid request and, with `speculative_tts`, its private TTS request. `None` when there was none.
        cancel: Option<SpecId>,
        /// The final transcript as a non-speculative `UserText`.
        input: MidInput,
    },
}

#[derive(Debug)]
struct Flight {
    id: SpecId,
    text: String,
    started_at: Duration,
    buffer: Vec<String>,
    audio: Vec<TtsOutput>,
    audio_samples: u64,
    audio_time: Duration,
    overflowed: bool,
    deltas: u64,
    reported_tokens: u64,
    done: bool,
    unusable: bool,
}

impl Flight {
    fn wasted_tokens(&self) -> u64 {
        self.deltas.max(self.reported_tokens)
    }
}

fn frame_duration(samples: usize, sample_rate: u32) -> Duration {
    let nanos = samples as u128 * 1_000_000_000 / u128::from(sample_rate);
    Duration::new(
        u64::try_from(nanos / 1_000_000_000).unwrap_or(u64::MAX),
        (nanos % 1_000_000_000) as u32,
    )
}

#[derive(Debug, Default)]
struct TurnProgress {
    started_at: Option<Duration>,
    silence_since: Option<Duration>,
    end_of_turn_p: Option<f32>,
    stable: String,
    speculations: u32,
    pending: Option<String>,
}

/// Decides when to speculate and whether to promote, for one conversation.
///
/// It does no I/O and has no clock: the caller passes timestamps and events in and acts on what comes back. The sequence for a turn is: feed STT events to [`observe`](Self::observe) (and call [`tick`](Self::tick) as time passes), answer a [`SpeculationAction::Start`] with [`start`](Self::start), route the mid's output to [`mid_output`](Self::mid_output), and finish with [`end_of_turn`](Self::end_of_turn). At most one speculation is in flight at a time, and a new one starts only after the previous one was discarded (last wins). [`Conversation`](crate::Conversation) wraps this sequence together with the turn state machine.
#[derive(Debug)]
pub struct Speculator {
    config: SpeculationConfig,
    can_speculate: bool,
    turn: TurnProgress,
    flight: Option<Flight>,
    promoted: Option<SpecId>,
    tts_promoted: Option<SpecId>,
    released: Option<PromotedTts>,
    stats: SpeculationStats,
}

impl Speculator {
    /// Creates a speculator for a mid with the given capabilities. Only `mid.can_speculate` is read.
    pub fn new(config: SpeculationConfig, mid: &Capabilities) -> Self {
        Self {
            config,
            can_speculate: mid.can_speculate,
            turn: TurnProgress::default(),
            flight: None,
            promoted: None,
            tts_promoted: None,
            released: None,
            stats: SpeculationStats::default(),
        }
    }

    /// The configuration given to [`new`](Self::new).
    pub fn config(&self) -> &SpeculationConfig {
        &self.config
    }

    /// Whether speculation can start: `config.enabled` is set and the mid can speculate. When `false`, `observe` and `tick` never return a `Start`, and `end_of_turn` always restarts.
    pub fn is_active(&self) -> bool {
        self.config.enabled && self.can_speculate
    }

    /// The speculation now running and not yet promoted or discarded, if any.
    pub fn in_flight(&self) -> Option<SpecId> {
        self.flight.as_ref().map(|flight| flight.id)
    }

    /// The counters so far, across all turns.
    pub fn stats(&self) -> SpeculationStats {
        self.stats
    }

    /// Feeds one STT event seen at `at`, and returns what to do about it. `at` must not go backwards.
    ///
    /// The first event of a turn fixes its start time for `max_speech_duration`. Then, by event:
    ///
    /// - `SpeechStarted`: the user is talking again, so the pause and end-of-turn hint are cleared and any speculation is discarded.
    /// - `SpeechStopped`: starts the silence clock if it is not running.
    /// - `Partial`: the stable text is the text up to `stable_prefix_len` (a byte offset), cut back to a whole word. If it changed, the end-of-turn hint and any pending start are cleared. A running speculation whose text no longer matches it (ignoring case and sentence punctuation) is discarded.
    /// - `Revision`: the stable text is cleared, and a speculation is discarded if `replaces_from` (a byte offset) falls inside the text it ran on.
    /// - `EndOfTurnHint`: records the probability.
    ///
    /// Any other event changes nothing. The call ends with a [`tick`](Self::tick) at `at`, so a `Start` may follow a `Discard` in the result.
    pub fn observe(&mut self, at: Duration, event: &SttEvent) -> Vec<SpeculationAction> {
        let mut actions = Vec::new();
        if self.turn.started_at.is_none() {
            self.turn.started_at = Some(at);
        }
        match event {
            SttEvent::SpeechStarted => {
                self.turn.silence_since = None;
                self.turn.end_of_turn_p = None;
                self.discard(&mut actions);
            }
            SttEvent::SpeechStopped => {
                self.turn.silence_since.get_or_insert(at);
            }
            SttEvent::Partial {
                text,
                stable_prefix_len,
            } => {
                let stable = stable_words(text, *stable_prefix_len);
                if stable != self.turn.stable {
                    self.turn.end_of_turn_p = None;
                    self.turn.pending = None;
                    self.turn.stable = stable.to_owned();
                }
                if self
                    .flight
                    .as_ref()
                    .is_some_and(|flight| normalise(&flight.text) != normalise(stable))
                {
                    self.discard(&mut actions);
                }
            }
            SttEvent::Revision { replaces_from } => {
                self.turn.stable.clear();
                self.turn.end_of_turn_p = None;
                self.turn.pending = None;
                if self
                    .flight
                    .as_ref()
                    .is_some_and(|flight| *replaces_from < flight.text.len())
                {
                    self.discard(&mut actions);
                }
            }
            SttEvent::EndOfTurnHint { p } => self.turn.end_of_turn_p = Some(*p),
            _ => {}
        }
        actions.extend(self.tick(at));
        actions
    }

    /// Checks at time `at` whether a speculation should start, without a new event, so that a silence can ripen. Returns one [`SpeculationAction::Start`] when all of these hold, and nothing otherwise:
    ///
    /// - speculation is active, none is in flight and none is waiting for [`start`](Self::start);
    /// - fewer than `max_retries` have started this turn, and the turn is at most `max_speech_duration` old;
    /// - the stable text has at least `min_stable_words` words;
    /// - the user has paused: silence of at least `min_silence`, or an end-of-turn hint of at least `min_end_of_turn_p`.
    ///
    /// The same text is offered once: a second call returns nothing until the stable text changes or the speculation is started and discarded.
    pub fn tick(&mut self, at: Duration) -> Vec<SpeculationAction> {
        if !self.eligible(at) {
            return Vec::new();
        }
        let text = self.turn.stable.clone();
        self.turn.pending = Some(text.clone());
        vec![SpeculationAction::Start { text }]
    }

    /// Starts the speculation announced by the last `Start` action, under `spec_id`, and returns the request to send to the mid: a partial, speculative `UserText` with the stable text. `at` is when it started, for the `saved` statistic.
    ///
    /// Returns `Error::InvalidTransition` if no start is pending, for example if the text changed since the action was returned.
    pub fn start(&mut self, at: Duration, spec_id: SpecId) -> Result<MidInput, Error> {
        let text = self.turn.pending.take().ok_or_else(|| {
            Error::InvalidTransition(format!(
                "speculation {} started with none pending",
                spec_id.0
            ))
        })?;
        if self.turn.speculations > 0 {
            self.stats.retries += 1;
        }
        self.turn.speculations += 1;
        self.stats.started += 1;
        self.flight = Some(Flight {
            id: spec_id,
            text: text.clone(),
            started_at: at,
            buffer: Vec::new(),
            audio: Vec::new(),
            audio_samples: 0,
            audio_time: Duration::ZERO,
            overflowed: false,
            deltas: 0,
            reported_tokens: 0,
            done: false,
            unusable: false,
        });
        Ok(MidInput::UserText {
            kind: TextKind::Partial,
            text,
            speculative: true,
        })
    }

    /// Takes one output of the mid for speculation `spec_id` and returns the TTS input it yields.
    ///
    /// Before promotion, text deltas are buffered and nothing is returned; `Done` marks the speculation finished and records its reported token count. Any other output makes the speculation unusable, so [`end_of_turn`](Self::end_of_turn) restarts it. Output for a speculation that is not in flight, or after it finished, is ignored and returns an empty list.
    ///
    /// After promotion, deltas pass straight to TTS as `Text`, and `Done` returns a `Flush` and ends the promotion. A `MidOutput::Error` returns `Error::Backend` with its message, and any non-text output returns `Error::Unsupported`; both end the promotion.
    pub fn mid_output(
        &mut self,
        spec_id: SpecId,
        output: &MidOutput,
    ) -> Result<Vec<TtsInput>, Error> {
        if self.promoted == Some(spec_id) {
            return Ok(match output {
                MidOutput::TextDelta { text } => vec![TtsInput::Text {
                    delta: text.clone(),
                }],
                MidOutput::Done { .. } => {
                    self.promoted = None;
                    vec![TtsInput::Flush]
                }
                MidOutput::Error { message } => {
                    self.promoted = None;
                    return Err(Error::Backend(message.clone()));
                }
                _ => {
                    self.promoted = None;
                    return Err(Error::Unsupported(format!(
                        "speculation {} sent output other than text after promotion",
                        spec_id.0
                    )));
                }
            });
        }
        let Some(flight) = self.flight.as_mut().filter(|flight| flight.id == spec_id) else {
            return Ok(Vec::new());
        };
        if flight.done {
            return Ok(Vec::new());
        }
        let private = self.config.speculative_tts && !flight.overflowed;
        Ok(match output {
            MidOutput::TextDelta { text } => {
                flight.deltas += 1;
                flight.buffer.push(text.clone());
                if private {
                    vec![TtsInput::Text {
                        delta: text.clone(),
                    }]
                } else {
                    Vec::new()
                }
            }
            MidOutput::Done { usage } => {
                flight.done = true;
                flight.reported_tokens = usage.output_tokens;
                if private {
                    vec![TtsInput::Flush]
                } else {
                    Vec::new()
                }
            }
            _ => {
                flight.unusable = true;
                Vec::new()
            }
        })
    }

    /// Takes one output of the private TTS request of speculation `spec_id` (see [`SpeculationConfig::speculative_tts`]) and says what to do with it.
    ///
    /// Before promotion the output is kept: [`TtsRoute::Held`], and nothing reaches the speaker. Audio counts against `speculative_audio_cap`; a `Done` marker costs nothing. A frame that would take the buffer past the cap is refused, the buffer is dropped (a gap in the middle could not be played) and the answer is [`TtsRoute::Full`], now and for every later output. After promotion, every output passes straight through as [`TtsRoute::Pass`] until the `Done`. Output of any other speculation, or with speculative TTS off, is [`TtsRoute::Ignored`].
    ///
    /// Returns `Error::Unsupported`, with nothing changed, for a frame whose sample rate is zero.
    pub fn tts_output(&mut self, spec_id: SpecId, output: &TtsOutput) -> Result<TtsRoute, Error> {
        if self.tts_promoted == Some(spec_id) {
            if matches!(output, TtsOutput::Done) {
                self.tts_promoted = None;
            }
            return Ok(TtsRoute::Pass(output.clone()));
        }
        let cap = self.config.speculative_audio_cap;
        let Some(flight) = self
            .flight
            .as_mut()
            .filter(|flight| flight.id == spec_id && self.config.speculative_tts)
        else {
            return Ok(TtsRoute::Ignored);
        };
        if flight.overflowed {
            return Ok(TtsRoute::Full);
        }
        if let TtsOutput::Audio { frame, .. } = output {
            if frame.sample_rate == 0 {
                return Err(Error::Unsupported(
                    "speculative audio with a sample rate of zero".into(),
                ));
            }
            let time = frame_duration(frame.samples.len(), frame.sample_rate);
            flight.audio_samples += frame.samples.len() as u64;
            flight.audio_time = flight.audio_time.saturating_add(time);
            if flight.audio_time > cap {
                flight.overflowed = true;
                flight.audio.clear();
                return Ok(TtsRoute::Full);
            }
        }
        flight.audio.push(output.clone());
        Ok(TtsRoute::Held)
    }

    /// The audio side of the promotion that [`end_of_turn`](Self::end_of_turn) just returned: the buffered audio to play first and whether the private TTS request continues. `None` after a restart, with speculative TTS off, or if already taken.
    pub fn take_promoted_tts(&mut self) -> Option<PromotedTts> {
        self.released.take()
    }

    /// Ends the turn at time `at` with the final transcript, and decides the outcome. The turn's progress is reset in every case.
    ///
    /// A speculation is promoted when it is usable and its text matches `final_text`: both are normalised (split on white space, sentence punctuation and quotes trimmed from each word's edges, lower-cased, joined with one space), then compared by edit distance against `max_edit_distance`. Otherwise it is discarded, its tokens counted as wasted, and the result asks for a restart that cancels it. With no speculation in flight the result is a restart with nothing to cancel.
    pub fn end_of_turn(
        &mut self,
        at: Duration,
        final_text: &str,
    ) -> Result<SpeculationOutcome, Error> {
        self.turn = TurnProgress::default();
        self.released = None;
        let restart = |cancel| SpeculationOutcome::Restart {
            cancel,
            input: MidInput::UserText {
                kind: TextKind::Final,
                text: final_text.to_owned(),
                speculative: false,
            },
        };
        let Some(flight) = self.flight.take() else {
            return Ok(restart(None));
        };
        if flight.unusable || !matches(&flight.text, final_text, self.config.max_edit_distance) {
            self.stats.discards += 1;
            self.stats.wasted_tokens += flight.wasted_tokens();
            self.stats.waste_audio(&flight);
            return Ok(restart(Some(flight.id)));
        }
        self.stats.hits += 1;
        self.stats.saved += at.saturating_sub(flight.started_at);
        if !flight.done {
            self.promoted = Some(flight.id);
        }
        if self.config.speculative_tts && !flight.overflowed {
            self.tts_promoted = Some(flight.id);
            self.released = Some(PromotedTts {
                audio: flight.audio,
                continues: true,
            });
            return Ok(SpeculationOutcome::Promote {
                spec_id: flight.id,
                tts: Vec::new(),
            });
        }
        if self.config.speculative_tts {
            self.stats.waste_audio(&flight);
            self.released = Some(PromotedTts {
                audio: Vec::new(),
                continues: false,
            });
        }
        let mut tts: Vec<TtsInput> = flight
            .buffer
            .into_iter()
            .map(|delta| TtsInput::Text { delta })
            .collect();
        if flight.done {
            tts.push(TtsInput::Flush);
        }
        Ok(SpeculationOutcome::Promote {
            spec_id: flight.id,
            tts,
        })
    }

    fn eligible(&self, at: Duration) -> bool {
        let turn = &self.turn;
        let Some(started_at) = turn.started_at else {
            return false;
        };
        let paused = turn
            .silence_since
            .is_some_and(|since| at.saturating_sub(since) >= self.config.min_silence)
            || turn
                .end_of_turn_p
                .is_some_and(|p| p >= self.config.min_end_of_turn_p);
        self.is_active()
            && self.flight.is_none()
            && turn.pending.is_none()
            && turn.speculations < self.config.max_retries
            && at.saturating_sub(started_at) <= self.config.max_speech_duration
            && turn.stable.split_whitespace().count() >= self.config.min_stable_words
            && paused
    }

    /// Drops any speculation and the turn's progress without a final transcript. The discard is counted.
    pub(crate) fn abandon(&mut self) {
        self.discard(&mut Vec::new());
        self.turn = TurnProgress::default();
    }

    fn discard(&mut self, actions: &mut Vec<SpeculationAction>) {
        self.turn.pending = None;
        if let Some(flight) = self.flight.take() {
            self.stats.discards += 1;
            self.stats.wasted_tokens += flight.wasted_tokens();
            self.stats.waste_audio(&flight);
            actions.push(SpeculationAction::Discard(flight.id));
        }
    }
}

fn stable_words(text: &str, stable_prefix_len: usize) -> &str {
    let mut end = stable_prefix_len.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut_inside_word = text[end..]
        .chars()
        .next()
        .is_some_and(|next| !next.is_whitespace());
    let stable = &text[..end];
    let stable = if cut_inside_word {
        stable
            .rfind(char::is_whitespace)
            .map_or("", |space| &stable[..space])
    } else {
        stable
    };
    stable.trim()
}

fn is_sentence_punctuation(c: char) -> bool {
    matches!(
        c,
        '.' | ','
            | '!'
            | '?'
            | ';'
            | ':'
            | '"'
            | '\''
            | '\u{2018}'
            | '\u{2019}'
            | '\u{201c}'
            | '\u{201d}'
            | '\u{ab}'
            | '\u{bb}'
            | '\u{2026}'
    )
}

fn normalise(text: &str) -> String {
    text.split_whitespace()
        .map(|word| word.trim_matches(is_sentence_punctuation).to_lowercase())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn matches(speculated: &str, final_text: &str, max_edit_distance: f32) -> bool {
    let speculated: Vec<char> = normalise(speculated).chars().collect();
    let final_text: Vec<char> = normalise(final_text).chars().collect();
    if speculated == final_text {
        return true;
    }
    let longer = speculated.len().max(final_text.len());
    let distance = levenshtein(&speculated, &final_text) as f32 / longer as f32;
    distance <= max_edit_distance
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}
