use std::num::NonZeroUsize;
use std::time::Duration;

use futures::StreamExt;
use futures::stream;

use crate::duplex::{Conversation, ConversationStep};
use crate::fakes::ScriptedStt;
use crate::latency::{Clock, LatencyReport, LatencyTracer, ManualClock, Mark, TurnTrace};
use crate::speculation::{SpeculationConfig, SpeculationStats};
use crate::turns::TurnAction;
use crate::types::{
    CancelTarget, CancelToken, Error, Event, Mid, MidInput, MidOutput, SpecId, Stt, SttEvent,
    TextKind, Tts, TtsInput, TtsOutput, TurnId,
};

/// Simulated time each stage takes in a benchmark turn.
///
/// The benchmark advances a [`ManualClock`] by these amounts, so results are exact and repeatable. Every delay defaults to zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct StageDelays {
    /// Time from the end of speech to the endpoint decision.
    pub endpointing: Duration,
    /// Time from the endpoint decision to the final transcript.
    pub stt_final: Duration,
    /// Time from the mid request to its first output.
    pub mid_first_token: Duration,
    /// Time from the text-to-speech request to its first audio.
    pub tts_first_audio: Duration,
    /// Time from the first audio to the first speaker sample.
    pub output: Duration,
}

impl StageDelays {
    /// Sets [`StageDelays::endpointing`].
    pub fn endpointing(mut self, value: Duration) -> Self {
        self.endpointing = value;
        self
    }
    /// Sets [`StageDelays::stt_final`].
    pub fn stt_final(mut self, value: Duration) -> Self {
        self.stt_final = value;
        self
    }
    /// Sets [`StageDelays::mid_first_token`].
    pub fn mid_first_token(mut self, value: Duration) -> Self {
        self.mid_first_token = value;
        self
    }
    /// Sets [`StageDelays::tts_first_audio`].
    pub fn tts_first_audio(mut self, value: Duration) -> Self {
        self.tts_first_audio = value;
        self
    }
    /// Sets [`StageDelays::output`].
    pub fn output(mut self, value: Duration) -> Self {
        self.output = value;
        self
    }
}

/// One scripted turn for the benchmark to replay.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct BenchTurn {
    /// The speech-to-text events the turn produces, in order.
    pub script: Vec<SttEvent>,
    /// How long each stage takes on this turn.
    pub delays: StageDelays,
    /// When each script event happens, as an offset from the start of the turn. Provisional.
    pub event_times: Vec<Duration>,
}

impl BenchTurn {
    /// Creates a turn from a speech-to-text script and its stage delays.
    pub fn new(script: Vec<SttEvent>, delays: StageDelays) -> Self {
        Self {
            script,
            delays,
            event_times: Vec::new(),
        }
    }

    /// Sets [`BenchTurn::event_times`].
    pub fn event_times(mut self, times: Vec<Duration>) -> Self {
        self.event_times = times;
        self
    }
}

/// Optional settings for [`run_benchmark_with`].
///
/// The default replays turns without speculation and attaches no hardware label.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct BenchmarkOptions {
    /// Speculation settings. When set, the replay speculates on partial transcripts and the run reports its [`SpeculationStats`].
    pub speculation: Option<SpeculationConfig>,
    /// A free-form label for the machine, copied into the run so results can be compared.
    pub hardware: Option<String>,
}

impl BenchmarkOptions {
    /// Sets [`BenchmarkOptions::speculation`].
    pub fn speculation(mut self, config: SpeculationConfig) -> Self {
        self.speculation = Some(config);
        self
    }
    /// Sets [`BenchmarkOptions::hardware`].
    pub fn hardware(mut self, label: impl Into<String>) -> Self {
        self.hardware = Some(label.into());
        self
    }
}

/// The result of replaying a list of turns.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BenchmarkRun {
    /// The latency trace of each turn, oldest first.
    pub traces: Vec<TurnTrace>,
    /// The latency table computed from [`BenchmarkRun::traces`].
    pub report: LatencyReport,
    /// The text the agent answered with on each turn, empty if it did not answer.
    pub agent_text: Vec<String>,
    /// Speculation totals, present only if speculation was enabled.
    pub speculation: Option<SpeculationStats>,
    /// The label from [`BenchmarkOptions::hardware`].
    pub hardware: Option<String>,
}

struct Turn<'a> {
    id: TurnId,
    delays: StageDelays,
    clock: &'a ManualClock,
    tracer: &'a mut LatencyTracer<ManualClock>,
}

impl Turn<'_> {
    fn mark_after(&mut self, delay: Duration, mark: Mark) -> Result<(), Error> {
        self.clock.advance(delay);
        self.mark(mark)
    }

    fn mark(&mut self, mark: Mark) -> Result<(), Error> {
        Ok(self.tracer.record(self.id, mark)?)
    }
}

/// Replays `turns` through `mid` and `tts` with default options.
///
/// See [`run_benchmark_with`].
///
/// # Errors
///
/// See [`run_benchmark_with`].
pub async fn run_benchmark(
    turns: &[BenchTurn],
    mid: &dyn Mid,
    tts: &dyn Tts,
    clock: &ManualClock,
) -> Result<BenchmarkRun, Error> {
    run_benchmark_with(turns, mid, tts, clock, &BenchmarkOptions::default()).await
}

/// Replays `turns` through `mid` and `tts`, measuring each stage on `clock`.
///
/// Each turn's script is played by a scripted speech-to-text stage and the clock is advanced by the turn's [`StageDelays`], so the report shows exactly those delays. With speculation enabled, the mid request may start before the endpoint, as a live conversation would.
///
/// # Errors
///
/// Returns [`Error::Unsupported`] unless `mid` takes and emits text only, [`Error::Backend`] if the mid stage reports an error, and any error the stages or tracer return.
pub async fn run_benchmark_with(
    turns: &[BenchTurn],
    mid: &dyn Mid,
    tts: &dyn Tts,
    clock: &ManualClock,
    options: &BenchmarkOptions,
) -> Result<BenchmarkRun, Error> {
    let caps = mid.capabilities();
    if !(caps.takes_text && caps.emits_text) || caps.takes_audio || caps.emits_audio {
        return Err(Error::Unsupported(
            "the benchmark replays text-in, text-out mids only".into(),
        ));
    }
    let Some(capacity) = NonZeroUsize::new(turns.len()) else {
        return Ok(BenchmarkRun {
            traces: Vec::new(),
            report: LatencyReport::from_traces(std::iter::empty()),
            agent_text: Vec::new(),
            speculation: options
                .speculation
                .as_ref()
                .map(|_| SpeculationStats::default()),
            hardware: options.hardware.clone(),
        });
    };
    let mut tracer = LatencyTracer::new(clock.clone(), capacity);
    let mut agent_text = Vec::with_capacity(turns.len());
    let mut stats = options
        .speculation
        .as_ref()
        .map(|_| SpeculationStats::default());
    for (bench_turn, id) in turns.iter().zip(0..) {
        let mut turn = Turn {
            id: TurnId(id),
            delays: bench_turn.delays,
            clock,
            tracer: &mut tracer,
        };
        let offsets = event_offsets(&bench_turn.event_times, bench_turn.script.len());
        let text = match (&options.speculation, stats.as_mut()) {
            (Some(config), Some(stats)) => {
                let (text, turn_stats) =
                    replay_speculative(&mut turn, &bench_turn.script, &offsets, mid, tts, config)
                        .await?;
                stats.add(turn_stats);
                text
            }
            _ => replay(&mut turn, &bench_turn.script, &offsets, mid, tts).await?,
        };
        agent_text.push(text);
    }
    let traces: Vec<TurnTrace> = tracer.turns().copied().collect();
    Ok(BenchmarkRun {
        report: LatencyReport::from_traces(&traces),
        traces,
        agent_text,
        speculation: stats,
        hardware: options.hardware.clone(),
    })
}

fn event_offsets(times: &[Duration], len: usize) -> Vec<Duration> {
    let mut latest = Duration::ZERO;
    (0..len)
        .map(|index| {
            latest = latest.max(times.get(index).copied().unwrap_or(latest));
            latest
        })
        .collect()
}

async fn replay(
    turn: &mut Turn<'_>,
    script: &[SttEvent],
    offsets: &[Duration],
    mid: &dyn Mid,
    tts: &dyn Tts,
) -> Result<String, Error> {
    turn.tracer.begin(turn.id)?;
    let stt = ScriptedStt::new(turn.id, script.to_vec());
    let mut heard = stt.run(stream::empty().boxed(), CancelToken::new());
    let start = turn.clock.now();
    let mut stopped_at = None;
    let mut finals = Vec::new();
    for offset in offsets {
        let Some(event) = heard.next().await else {
            break;
        };
        match event?.kind {
            SttEvent::SpeechStopped => stopped_at = Some(*offset),
            SttEvent::Final { text, .. } => finals.push(text),
            _ => {}
        }
    }
    let Some(stopped_at) = stopped_at else {
        return Ok(String::new());
    };
    turn.clock.set(start + stopped_at);
    turn.mark(Mark::SpeechEnd)?;
    turn.mark_after(turn.delays.endpointing, Mark::EndpointDecision)?;
    if finals.is_empty() {
        return Ok(String::new());
    }
    turn.mark_after(turn.delays.stt_final, Mark::SttFinal)?;
    turn.mark(Mark::MidRequest)?;

    let id = turn.id;
    let mid_input = finals.into_iter().zip(0..).map(move |(text, seq)| {
        Event::new(
            id,
            seq,
            MidInput::UserText {
                kind: TextKind::Final,
                text,
                speculative: false,
            },
        )
    });
    let mut answer = mid.run(stream::iter(mid_input).boxed(), CancelToken::new());
    let mut text = String::new();
    let mut answered = false;
    while let Some(event) = answer.next().await {
        match event?.kind {
            MidOutput::TextDelta { text: delta } => {
                if !answered {
                    answered = true;
                    turn.mark_after(turn.delays.mid_first_token, Mark::FirstMidToken)?;
                }
                text.push_str(&delta);
            }
            MidOutput::Error { message } => return Err(Error::Backend(message)),
            _ => {}
        }
    }
    if !answered {
        return Ok(text);
    }

    turn.mark(Mark::TtsRequest)?;
    let tts_input = [
        TtsInput::Text {
            delta: text.clone(),
        },
        TtsInput::Flush,
    ]
    .into_iter()
    .zip(0..)
    .map(move |(kind, seq)| Event::new(id, seq, kind));
    let mut speech = tts.run(stream::iter(tts_input).boxed(), CancelToken::new());
    let mut spoken = false;
    while let Some(event) = speech.next().await {
        if let TtsOutput::Audio { .. } = event?.kind
            && !spoken
        {
            spoken = true;
            turn.mark_after(turn.delays.tts_first_audio, Mark::FirstTtsAudio)?;
            turn.mark_after(turn.delays.output, Mark::FirstSpeakerSample)?;
        }
    }
    Ok(text)
}

struct Speculation {
    id: SpecId,
    started_at: Duration,
}

struct SpeculativeTurn<'a, 'b> {
    turn: &'a mut Turn<'b>,
    conversation: Conversation,
    marks: Vec<(Duration, Mark)>,
    live: Option<Speculation>,
}

impl SpeculativeTurn<'_, '_> {
    async fn apply(
        &mut self,
        at: Duration,
        step: ConversationStep,
        mid: &dyn Mid,
    ) -> Result<(), Error> {
        for action in &step.actions {
            if let TurnAction::Cancel(CancelTarget::Spec(id)) = action
                && self.live.as_ref().is_some_and(|live| live.id == *id)
            {
                self.live = None;
            }
        }
        let Some((id, input)) = step.speculation else {
            return Ok(());
        };
        if !self
            .marks
            .iter()
            .any(|(_, mark)| *mark == Mark::SpeculationStart)
        {
            self.marks.push((at, Mark::SpeculationStart));
        }
        let request = Event::new(self.turn.id, 0, input);
        let mut output = mid.run(stream::iter([request]).boxed(), CancelToken::new());
        while let Some(event) = output.next().await {
            self.conversation.speculation_output(id, &event?.kind)?;
        }
        self.live = Some(Speculation { id, started_at: at });
        Ok(())
    }

    fn abandon(mut self) -> Result<(String, SpeculationStats), Error> {
        self.conversation.abandon_speculation();
        let stats = self.conversation.speculation_stats();
        self.record()?;
        Ok((String::new(), stats))
    }

    fn record(self) -> Result<(), Error> {
        let mut marks = self.marks;
        marks.sort_by_key(|(at, _)| *at);
        for (at, mark) in marks {
            self.turn.clock.set(at.max(self.turn.clock.now()));
            self.turn.mark(mark)?;
        }
        Ok(())
    }
}

async fn replay_speculative(
    turn: &mut Turn<'_>,
    script: &[SttEvent],
    offsets: &[Duration],
    mid: &dyn Mid,
    tts: &dyn Tts,
    config: &SpeculationConfig,
) -> Result<(String, SpeculationStats), Error> {
    turn.tracer.begin(turn.id)?;
    let start = turn.clock.now();
    let delays = turn.delays;
    let id = turn.id;
    let mut replay = SpeculativeTurn {
        turn,
        conversation: Conversation::new().with_speculation(config.clone(), &mid.capabilities()),
        marks: Vec::new(),
        live: None,
    };
    let stt = ScriptedStt::new(id, script.to_vec());
    let mut heard = stt.run(stream::empty().boxed(), CancelToken::new());
    let mut stopped_at = None;
    let mut last = start;
    let mut finals = Vec::new();
    for offset in offsets {
        let Some(event) = heard.next().await else {
            break;
        };
        let event = event?.kind;
        last = start + *offset;
        match &event {
            SttEvent::SpeechStopped => stopped_at = Some(last),
            SttEvent::Final { text, .. } => finals.push(text.clone()),
            _ => {}
        }
        let step = replay.conversation.stt_event(last, &event)?;
        replay.apply(last, step, mid).await?;
    }
    let Some(speech_end) = stopped_at else {
        return replay.abandon();
    };
    replay.marks.push((speech_end, Mark::SpeechEnd));
    if config.min_silence <= delays.endpointing {
        let at = (speech_end + config.min_silence).max(last);
        let step = replay.conversation.tick(at)?;
        replay.apply(at, step, mid).await?;
    }
    let endpoint = speech_end + delays.endpointing;
    replay.marks.push((endpoint, Mark::EndpointDecision));
    if finals.is_empty() {
        return replay.abandon();
    }
    let final_at = endpoint + delays.stt_final;
    let joined = finals.join(" ");
    replay.marks.push((final_at, Mark::SttFinal));
    let step = replay.conversation.end_of_turn(final_at, &joined)?;

    let (requested_at, tts_input) = match (step.promoted, replay.live.as_ref()) {
        (Some(_), Some(live)) => (live.started_at, step.tts_input),
        _ => {
            let input = finals.into_iter().zip(0..).map(move |(text, seq)| {
                Event::new(
                    id,
                    seq,
                    MidInput::UserText {
                        kind: TextKind::Final,
                        text,
                        speculative: false,
                    },
                )
            });
            let mut answer = mid.run(stream::iter(input).boxed(), CancelToken::new());
            let mut tts_input = Vec::new();
            while let Some(event) = answer.next().await {
                match event?.kind {
                    MidOutput::TextDelta { text } => tts_input.push(TtsInput::Text { delta: text }),
                    MidOutput::Done { .. } => tts_input.push(TtsInput::Flush),
                    MidOutput::Error { message } => return Err(Error::Backend(message)),
                    _ => {}
                }
            }
            (final_at, tts_input)
        }
    };
    let stats = replay.conversation.speculation_stats();
    replay.marks.push((requested_at, Mark::MidRequest));
    let text: String = tts_input
        .iter()
        .filter_map(|input| match input {
            TtsInput::Text { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    if text.is_empty() {
        replay.record()?;
        return Ok((text, stats));
    }
    let first_token = requested_at + delays.mid_first_token;
    let tts_request = first_token.max(final_at);
    replay.marks.push((first_token, Mark::FirstMidToken));
    replay.marks.push((tts_request, Mark::TtsRequest));
    let tts_input = [
        TtsInput::Text {
            delta: text.clone(),
        },
        TtsInput::Flush,
    ]
    .into_iter()
    .zip(0..)
    .map(move |(kind, seq)| Event::new(id, seq, kind));
    let mut speech = tts.run(stream::iter(tts_input).boxed(), CancelToken::new());
    let mut spoken = false;
    while let Some(event) = speech.next().await {
        if let TtsOutput::Audio { .. } = event?.kind {
            spoken = true;
        }
    }
    if spoken {
        let audio = tts_request + delays.tts_first_audio;
        replay.marks.push((audio, Mark::FirstTtsAudio));
        replay
            .marks
            .push((audio + delays.output, Mark::FirstSpeakerSample));
    }
    replay.record()?;
    Ok((text, stats))
}
