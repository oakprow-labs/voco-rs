use std::mem;
use std::time::Duration;

use crate::types::{
    Capabilities, Error, MidInput, MidOutput, SpecId, SttEvent, TextKind, TtsInput,
};

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SpeculationConfig {
    pub enabled: bool,
    pub min_stable_words: usize,
    pub min_silence: Duration,
    pub min_end_of_turn_p: f32,
    pub max_speech_duration: Duration,
    pub max_retries: u32,
    pub max_edit_distance: f32,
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
        }
    }
}

impl SpeculationConfig {
    pub fn enabled(mut self, value: bool) -> Self {
        self.enabled = value;
        self
    }
    pub fn min_stable_words(mut self, value: usize) -> Self {
        self.min_stable_words = value;
        self
    }
    pub fn min_silence(mut self, value: Duration) -> Self {
        self.min_silence = value;
        self
    }
    pub fn min_end_of_turn_p(mut self, value: f32) -> Self {
        self.min_end_of_turn_p = value;
        self
    }
    pub fn max_speech_duration(mut self, value: Duration) -> Self {
        self.max_speech_duration = value;
        self
    }
    pub fn max_retries(mut self, value: u32) -> Self {
        self.max_retries = value;
        self
    }
    pub fn max_edit_distance(mut self, value: f32) -> Self {
        self.max_edit_distance = value;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpeculationStats {
    pub started: u64,
    pub retries: u64,
    pub hits: u64,
    pub discards: u64,
    pub wasted_tokens: u64,
    pub saved: Duration,
}

impl SpeculationStats {
    pub(crate) fn add(&mut self, other: SpeculationStats) {
        self.started += other.started;
        self.retries += other.retries;
        self.hits += other.hits;
        self.discards += other.discards;
        self.wasted_tokens += other.wasted_tokens;
        self.saved += other.saved;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpeculationAction {
    Start { text: String },
    Discard(SpecId),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SpeculationOutcome {
    Promote {
        spec_id: SpecId,
        tts: Vec<TtsInput>,
    },
    Restart {
        cancel: Option<SpecId>,
        input: MidInput,
    },
}

#[derive(Debug)]
struct Flight {
    id: SpecId,
    text: String,
    started_at: Duration,
    buffer: Vec<String>,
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

#[derive(Debug, Default)]
struct TurnProgress {
    started_at: Option<Duration>,
    silence_since: Option<Duration>,
    end_of_turn_p: Option<f32>,
    stable: String,
    speculations: u32,
    pending: Option<String>,
}

#[derive(Debug)]
pub struct Speculator {
    config: SpeculationConfig,
    can_speculate: bool,
    turn: TurnProgress,
    flight: Option<Flight>,
    promoted: Option<SpecId>,
    stats: SpeculationStats,
}

impl Speculator {
    pub fn new(config: SpeculationConfig, mid: &Capabilities) -> Self {
        Self {
            config,
            can_speculate: mid.can_speculate,
            turn: TurnProgress::default(),
            flight: None,
            promoted: None,
            stats: SpeculationStats::default(),
        }
    }

    pub fn config(&self) -> &SpeculationConfig {
        &self.config
    }

    pub fn is_active(&self) -> bool {
        self.config.enabled && self.can_speculate
    }

    pub fn in_flight(&self) -> Option<SpecId> {
        self.flight.as_ref().map(|flight| flight.id)
    }

    pub fn stats(&self) -> SpeculationStats {
        self.stats
    }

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

    pub fn tick(&mut self, at: Duration) -> Vec<SpeculationAction> {
        if !self.eligible(at) {
            return Vec::new();
        }
        let text = self.turn.stable.clone();
        self.turn.pending = Some(text.clone());
        vec![SpeculationAction::Start { text }]
    }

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
        match output {
            MidOutput::TextDelta { text } => {
                flight.deltas += 1;
                flight.buffer.push(text.clone());
            }
            MidOutput::Done { usage } => {
                flight.done = true;
                flight.reported_tokens = usage.output_tokens;
            }
            _ => flight.unusable = true,
        }
        Ok(Vec::new())
    }

    pub fn end_of_turn(
        &mut self,
        at: Duration,
        final_text: &str,
    ) -> Result<SpeculationOutcome, Error> {
        self.turn = TurnProgress::default();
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
            return Ok(restart(Some(flight.id)));
        }
        self.stats.hits += 1;
        self.stats.saved += at.saturating_sub(flight.started_at);
        let mut tts: Vec<TtsInput> = flight
            .buffer
            .into_iter()
            .map(|delta| TtsInput::Text { delta })
            .collect();
        if flight.done {
            tts.push(TtsInput::Flush);
        } else {
            self.promoted = Some(flight.id);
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

    pub(crate) fn abandon(&mut self) {
        self.discard(&mut Vec::new());
        self.turn = TurnProgress::default();
    }

    fn discard(&mut self, actions: &mut Vec<SpeculationAction>) {
        self.turn.pending = None;
        if let Some(flight) = self.flight.take() {
            self.stats.discards += 1;
            self.stats.wasted_tokens += flight.wasted_tokens();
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
