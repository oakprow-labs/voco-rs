use std::num::NonZeroUsize;
use std::time::Duration;

use futures::StreamExt;
use futures::stream;

use crate::fakes::ScriptedStt;
use crate::latency::{LatencyReport, LatencyTracer, ManualClock, Mark, TurnTrace};
use crate::types::{
    CancelToken, Error, Event, Mid, MidInput, MidOutput, Stt, SttEvent, TextKind, Tts, TtsInput,
    TtsOutput, TurnId,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct StageDelays {
    pub endpointing: Duration,
    pub stt_final: Duration,
    pub mid_first_token: Duration,
    pub tts_first_audio: Duration,
    pub output: Duration,
}

impl StageDelays {
    pub fn endpointing(mut self, value: Duration) -> Self {
        self.endpointing = value;
        self
    }
    pub fn stt_final(mut self, value: Duration) -> Self {
        self.stt_final = value;
        self
    }
    pub fn mid_first_token(mut self, value: Duration) -> Self {
        self.mid_first_token = value;
        self
    }
    pub fn tts_first_audio(mut self, value: Duration) -> Self {
        self.tts_first_audio = value;
        self
    }
    pub fn output(mut self, value: Duration) -> Self {
        self.output = value;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct BenchTurn {
    pub script: Vec<SttEvent>,
    pub delays: StageDelays,
}

impl BenchTurn {
    pub fn new(script: Vec<SttEvent>, delays: StageDelays) -> Self {
        Self { script, delays }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BenchmarkRun {
    pub traces: Vec<TurnTrace>,
    pub report: LatencyReport,
    pub agent_text: Vec<String>,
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

pub async fn run_benchmark(
    turns: &[BenchTurn],
    mid: &dyn Mid,
    tts: &dyn Tts,
    clock: &ManualClock,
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
        });
    };
    let mut tracer = LatencyTracer::new(clock.clone(), capacity);
    let mut agent_text = Vec::with_capacity(turns.len());
    for (bench_turn, id) in turns.iter().zip(0..) {
        let mut turn = Turn {
            id: TurnId(id),
            delays: bench_turn.delays,
            clock,
            tracer: &mut tracer,
        };
        agent_text.push(replay(&mut turn, &bench_turn.script, mid, tts).await?);
    }
    let traces: Vec<TurnTrace> = tracer.turns().copied().collect();
    Ok(BenchmarkRun {
        report: LatencyReport::from_traces(&traces),
        traces,
        agent_text,
    })
}

async fn replay(
    turn: &mut Turn<'_>,
    script: &[SttEvent],
    mid: &dyn Mid,
    tts: &dyn Tts,
) -> Result<String, Error> {
    turn.tracer.begin(turn.id)?;
    let stt = ScriptedStt::new(turn.id, script.to_vec());
    let mut heard = stt.run(stream::empty().boxed(), CancelToken::new());
    let mut stopped = false;
    let mut finals = Vec::new();
    while let Some(event) = heard.next().await {
        match event?.kind {
            SttEvent::SpeechStopped => stopped = true,
            SttEvent::Final { text, .. } => finals.push(text),
            _ => {}
        }
    }
    if !stopped {
        return Ok(String::new());
    }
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
