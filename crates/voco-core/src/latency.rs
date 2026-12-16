use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::types::TurnId;

pub trait Clock: Send + Sync {
    fn now(&self) -> Duration;
}

#[derive(Clone, Copy, Debug)]
pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ManualClock(Arc<AtomicU64>);

fn nanos(value: Duration) -> u64 {
    u64::try_from(value.as_nanos()).unwrap_or(u64::MAX)
}

impl ManualClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, now: Duration) {
        self.0.store(nanos(now), Ordering::Release);
    }

    pub fn advance(&self, by: Duration) {
        let by = nanos(by);
        let mut current = self.0.load(Ordering::Acquire);
        while let Err(actual) = self.0.compare_exchange_weak(
            current,
            current.saturating_add(by),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            current = actual;
        }
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_nanos(self.0.load(Ordering::Acquire))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Mark {
    SpeechEnd,
    EndpointDecision,
    SttFinal,
    SpeculationStart,
    MidRequest,
    FirstMidToken,
    TtsRequest,
    FirstTtsAudio,
    FirstSpeakerSample,
}

const MARK_COUNT: usize = 9;

impl Mark {
    fn index(self) -> usize {
        match self {
            Mark::SpeechEnd => 0,
            Mark::EndpointDecision => 1,
            Mark::SttFinal => 2,
            Mark::SpeculationStart => 3,
            Mark::MidRequest => 4,
            Mark::FirstMidToken => 5,
            Mark::TtsRequest => 6,
            Mark::FirstTtsAudio => 7,
            Mark::FirstSpeakerSample => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LatencyRow {
    Endpointing,
    SttFinal,
    MidFirstToken,
    TtsFirstAudio,
    Total,
}

impl LatencyRow {
    pub const ALL: [LatencyRow; 5] = [
        LatencyRow::Endpointing,
        LatencyRow::SttFinal,
        LatencyRow::MidFirstToken,
        LatencyRow::TtsFirstAudio,
        LatencyRow::Total,
    ];

    pub fn span(self) -> (Mark, Mark) {
        match self {
            LatencyRow::Endpointing => (Mark::SpeechEnd, Mark::EndpointDecision),
            LatencyRow::SttFinal => (Mark::EndpointDecision, Mark::SttFinal),
            LatencyRow::MidFirstToken => (Mark::MidRequest, Mark::FirstMidToken),
            LatencyRow::TtsFirstAudio => (Mark::TtsRequest, Mark::FirstTtsAudio),
            LatencyRow::Total => (Mark::SpeechEnd, Mark::FirstSpeakerSample),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LatencyRow::Endpointing => "VAD and endpointing",
            LatencyRow::SttFinal => "STT final after endpoint",
            LatencyRow::MidFirstToken => "LLM time to first token",
            LatencyRow::TtsFirstAudio => "TTS first audio",
            LatencyRow::Total => "Total",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TraceError {
    ClockWentBackwards { last: Duration, now: Duration },
    TurnEvicted { turn_id: TurnId },
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TraceError::ClockWentBackwards { last, now } => {
                write!(f, "clock went backwards from {last:?} to {now:?}")
            }
            TraceError::TurnEvicted { turn_id } => {
                write!(f, "turn {} was already evicted from the tracer", turn_id.0)
            }
        }
    }
}

impl std::error::Error for TraceError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnTrace {
    turn_id: TurnId,
    marks: [Option<Duration>; MARK_COUNT],
}

impl TurnTrace {
    fn new(turn_id: TurnId) -> Self {
        Self {
            turn_id,
            marks: [None; MARK_COUNT],
        }
    }

    pub fn turn_id(&self) -> TurnId {
        self.turn_id
    }

    pub fn mark(&self, mark: Mark) -> Option<Duration> {
        self.marks[mark.index()]
    }

    pub fn row(&self, row: LatencyRow) -> Option<Duration> {
        let (start, end) = row.span();
        Some(self.mark(end)?.saturating_sub(self.mark(start)?))
    }

    fn set_once(&mut self, mark: Mark, at: Duration) {
        let resumed = mark == Mark::SpeechEnd
            && self.mark(Mark::EndpointDecision).is_none()
            && self.mark(Mark::SpeechEnd).is_some_and(|first| first != at);
        if resumed {
            self.marks = [None; MARK_COUNT];
        }
        self.marks[mark.index()].get_or_insert(at);
    }
}

#[derive(Debug)]
pub struct LatencyTracer<C> {
    clock: C,
    turns: VecDeque<TurnTrace>,
    capacity: usize,
    last: Duration,
    evicted: u64,
    newest_evicted: Option<TurnId>,
}

impl<C: Clock> LatencyTracer<C> {
    pub fn new(clock: C, capacity: NonZeroUsize) -> Self {
        Self {
            clock,
            turns: VecDeque::with_capacity(capacity.get()),
            capacity: capacity.get(),
            last: Duration::ZERO,
            evicted: 0,
            newest_evicted: None,
        }
    }

    pub fn record(&mut self, turn_id: TurnId, mark: Mark) -> Result<(), TraceError> {
        let now = self.clock.now();
        if now < self.last {
            return Err(TraceError::ClockWentBackwards {
                last: self.last,
                now,
            });
        }
        let turn = self.turn_mut(turn_id)?;
        turn.set_once(mark, now);
        self.last = now;
        Ok(())
    }

    pub fn begin(&mut self, turn_id: TurnId) -> Result<(), TraceError> {
        self.turn_mut(turn_id).map(|_| ())
    }

    pub fn turns(&self) -> impl Iterator<Item = &TurnTrace> {
        self.turns.iter()
    }

    pub fn evicted(&self) -> u64 {
        self.evicted
    }

    pub fn report(&self) -> LatencyReport {
        LatencyReport::from_traces(self.turns())
    }

    fn turn_mut(&mut self, turn_id: TurnId) -> Result<&mut TurnTrace, TraceError> {
        let found = self.turns.iter().rposition(|turn| turn.turn_id == turn_id);
        let index = match found {
            Some(index) => index,
            None => {
                if self
                    .newest_evicted
                    .is_some_and(|newest| turn_id.0 <= newest.0)
                {
                    return Err(TraceError::TurnEvicted { turn_id });
                }
                if self.turns.len() == self.capacity {
                    if let Some(oldest) = self.turns.pop_front() {
                        self.newest_evicted = Some(oldest.turn_id);
                    }
                    self.evicted += 1;
                }
                self.turns.push_back(TurnTrace::new(turn_id));
                self.turns.len() - 1
            }
        };
        Ok(&mut self.turns[index])
    }
}

pub fn percentile(samples: &[Duration], percent: u8) -> Option<Duration> {
    if samples.is_empty() || !(1..=100).contains(&percent) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = (usize::from(percent) * sorted.len()).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied()
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RowSummary {
    pub row: LatencyRow,
    pub samples: usize,
    pub incomplete: usize,
    pub p50: Option<Duration>,
    pub p90: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatencyReport {
    rows: Vec<RowSummary>,
}

impl LatencyReport {
    pub fn from_traces<'a>(traces: impl IntoIterator<Item = &'a TurnTrace>) -> Self {
        let traces: Vec<&TurnTrace> = traces.into_iter().collect();
        let rows = LatencyRow::ALL
            .iter()
            .map(|&row| {
                let (start, _) = row.span();
                let started = traces.iter().filter(|trace| trace.mark(start).is_some());
                let samples: Vec<Duration> =
                    started.clone().filter_map(|trace| trace.row(row)).collect();
                RowSummary {
                    row,
                    samples: samples.len(),
                    incomplete: started.count() - samples.len(),
                    p50: percentile(&samples, 50),
                    p90: percentile(&samples, 90),
                }
            })
            .collect();
        Self { rows }
    }

    pub fn rows(&self) -> &[RowSummary] {
        &self.rows
    }

    pub fn row(&self, row: LatencyRow) -> Option<&RowSummary> {
        self.rows.iter().find(|summary| summary.row == row)
    }
}

struct Millis(Option<Duration>);

impl fmt::Display for Millis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(value) => write!(f, "{:.1}", value.as_secs_f64() * 1000.0),
            None => f.write_str("-"),
        }
    }
}

impl fmt::Display for LatencyReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "| Stage | n | incomplete | p50 ms | p90 ms |")?;
        writeln!(f, "|---|---|---|---|---|")?;
        for summary in &self.rows {
            writeln!(
                f,
                "| {} | {} | {} | {} | {} |",
                summary.row.label(),
                summary.samples,
                summary.incomplete,
                Millis(summary.p50),
                Millis(summary.p90),
            )?;
        }
        Ok(())
    }
}
