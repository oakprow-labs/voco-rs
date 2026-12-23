use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::types::TurnId;

/// A source of time as an offset from an arbitrary origin.
///
/// The tracer reads time only through this trait, so tests and benchmarks can drive it with a [`ManualClock`].
pub trait Clock: Send + Sync {
    /// Returns the time elapsed since the clock's origin.
    ///
    /// Successive calls should not go backwards; [`LatencyTracer`] reports it as a [`TraceError`] if they do.
    fn now(&self) -> Duration;
}

/// A [`Clock`] backed by [`Instant`], measuring from the moment it was created.
#[derive(Clone, Copy, Debug)]
pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    /// Creates a clock whose origin is now.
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

/// A [`Clock`] that only moves when told to, for deterministic tests and benchmarks.
///
/// Clones share one time, so a clone held by a tracer follows changes made through another.
#[derive(Clone, Debug, Default)]
pub struct ManualClock(Arc<AtomicU64>);

fn nanos(value: Duration) -> u64 {
    u64::try_from(value.as_nanos()).unwrap_or(u64::MAX)
}

impl ManualClock {
    /// Creates a clock that reads zero.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the clock to `now`, even if that is earlier than the current reading.
    pub fn set(&self, now: Duration) {
        self.0.store(nanos(now), Ordering::Release);
    }

    /// Moves the clock forward by `by`, saturating at the largest representable time.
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

/// A point in a turn's life at which the tracer records a timestamp.
///
/// A [`LatencyRow`] is the span between two marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Mark {
    /// The voice activity detector saw the user stop speaking.
    SpeechEnd,
    /// The turn manager decided the user's turn is over.
    EndpointDecision,
    /// The speech-to-text stage delivered its final transcript.
    SttFinal,
    /// A speculative request to the mid stage was started before the endpoint.
    SpeculationStart,
    /// The request that produces the agent's answer was sent to the mid stage.
    MidRequest,
    /// The mid stage produced its first output.
    FirstMidToken,
    /// Text was sent to the text-to-speech stage.
    TtsRequest,
    /// The text-to-speech stage produced its first audio.
    FirstTtsAudio,
    /// The first sample of the answer reached the speaker.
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

/// One line of the latency table: a named span between two [`Mark`]s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LatencyRow {
    /// From [`Mark::SpeechEnd`] to [`Mark::EndpointDecision`].
    Endpointing,
    /// From [`Mark::EndpointDecision`] to [`Mark::SttFinal`].
    SttFinal,
    /// From [`Mark::MidRequest`] to [`Mark::FirstMidToken`].
    MidFirstToken,
    /// From [`Mark::TtsRequest`] to [`Mark::FirstTtsAudio`].
    TtsFirstAudio,
    /// From [`Mark::SpeechEnd`] to [`Mark::FirstSpeakerSample`].
    Total,
}

impl LatencyRow {
    /// Every row, in the order a report lists them.
    pub const ALL: [LatencyRow; 5] = [
        LatencyRow::Endpointing,
        LatencyRow::SttFinal,
        LatencyRow::MidFirstToken,
        LatencyRow::TtsFirstAudio,
        LatencyRow::Total,
    ];

    /// Returns the marks that start and end this row.
    pub fn span(self) -> (Mark, Mark) {
        match self {
            LatencyRow::Endpointing => (Mark::SpeechEnd, Mark::EndpointDecision),
            LatencyRow::SttFinal => (Mark::EndpointDecision, Mark::SttFinal),
            LatencyRow::MidFirstToken => (Mark::MidRequest, Mark::FirstMidToken),
            LatencyRow::TtsFirstAudio => (Mark::TtsRequest, Mark::FirstTtsAudio),
            LatencyRow::Total => (Mark::SpeechEnd, Mark::FirstSpeakerSample),
        }
    }

    /// Returns the row's human-readable name, as printed in reports.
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

/// Why the tracer refused to record a mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TraceError {
    /// The clock read earlier than the previous recorded mark.
    ClockWentBackwards {
        /// The time of the previous recorded mark.
        last: Duration,
        /// The earlier time the clock read now.
        now: Duration,
    },
    /// The turn was dropped from the tracer to make room for newer turns.
    TurnEvicted {
        /// The turn that is no longer tracked.
        turn_id: TurnId,
    },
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

/// The timestamps recorded for one turn, one optional slot per [`Mark`].
///
/// Each mark keeps its first timestamp, except that a new [`Mark::SpeechEnd`] before the endpoint decision clears the turn, because the user resumed speaking.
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

    /// Returns the turn this trace belongs to.
    pub fn turn_id(&self) -> TurnId {
        self.turn_id
    }

    /// Returns when `mark` was recorded, or `None` if it has not been.
    pub fn mark(&self, mark: Mark) -> Option<Duration> {
        self.marks[mark.index()]
    }

    /// Returns the duration of `row`, or `None` if either end of its span is missing.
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

/// Records [`Mark`] timestamps per turn and keeps the most recent turns.
///
/// When it holds `capacity` turns, starting a new one evicts the oldest.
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
    /// Creates a tracer that reads `clock` and keeps at most `capacity` turns.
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

    /// Records `mark` for `turn_id` at the clock's current time, starting the turn if needed.
    ///
    /// # Errors
    ///
    /// Returns [`TraceError::ClockWentBackwards`] if the clock reads earlier than the last record, and [`TraceError::TurnEvicted`] if the turn was already dropped.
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

    /// Starts tracking `turn_id` without recording a mark.
    ///
    /// # Errors
    ///
    /// Returns [`TraceError::TurnEvicted`] if the turn was already dropped.
    pub fn begin(&mut self, turn_id: TurnId) -> Result<(), TraceError> {
        self.turn_mut(turn_id).map(|_| ())
    }

    /// Iterates over the kept turns, oldest first.
    pub fn turns(&self) -> impl Iterator<Item = &TurnTrace> {
        self.turns.iter()
    }

    /// Returns how many turns have been dropped to stay within capacity.
    pub fn evicted(&self) -> u64 {
        self.evicted
    }

    /// Summarises the kept turns as a [`LatencyReport`].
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

/// Returns the nearest-rank `percent` percentile of `samples`.
///
/// Returns `None` if `samples` is empty or `percent` is outside `1..=100`.
pub fn percentile(samples: &[Duration], percent: u8) -> Option<Duration> {
    if samples.is_empty() || !(1..=100).contains(&percent) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = (usize::from(percent) * sorted.len()).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied()
}

/// The statistics of one [`LatencyRow`] over many turns.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RowSummary {
    /// The row summarised.
    pub row: LatencyRow,
    /// Turns where both ends of the row's span were recorded.
    pub samples: usize,
    /// Turns that reached the start of the span but not its end.
    pub incomplete: usize,
    /// Median of the samples, or `None` if there are none.
    pub p50: Option<Duration>,
    /// 90th percentile of the samples, or `None` if there are none.
    pub p90: Option<Duration>,
}

/// A latency table with one [`RowSummary`] per [`LatencyRow`].
///
/// Its [`Display`](std::fmt::Display) output is a Markdown table in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatencyReport {
    rows: Vec<RowSummary>,
}

impl LatencyReport {
    /// Builds a report from the given turn traces.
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

    /// Returns every row summary, in [`LatencyRow::ALL`] order.
    pub fn rows(&self) -> &[RowSummary] {
        &self.rows
    }

    /// Returns the summary of `row`.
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
