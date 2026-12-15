use std::time::Duration;

use futures::StreamExt;
use futures::executor::block_on;
use futures::stream::{self, BoxStream};
use voco_core::{
    BenchTurn, CancelToken, Capabilities, Clock, EchoMid, Error, Event, EventStream, LatencyRow,
    LoopbackAudioMid, ManualClock, Mark, Mid, MidInput, MidOutput, ScriptedTts, StageDelays,
    SttEvent, run_benchmark,
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn script(text: &str) -> Vec<SttEvent> {
    vec![
        SttEvent::SpeechStarted,
        SttEvent::Final {
            text: text.into(),
            start_ms: 0,
            end_ms: 800,
        },
        SttEvent::SpeechStopped,
    ]
}

fn delays(mid_ms: u64) -> StageDelays {
    StageDelays::default()
        .endpointing(ms(300))
        .stt_final(ms(40))
        .mid_first_token(ms(mid_ms))
        .tts_first_audio(ms(120))
        .output(ms(20))
}

struct SilentMid;

impl Mid for SilentMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        stream::empty().boxed()
    }
}

#[test]
fn delays_have_zero_defaults_and_setters() {
    let delays = delays(250);
    assert_eq!(StageDelays::default().endpointing, Duration::ZERO);
    assert_eq!(delays.endpointing, ms(300));
    assert_eq!(delays.stt_final, ms(40));
    assert_eq!(delays.mid_first_token, ms(250));
    assert_eq!(delays.tts_first_audio, ms(120));
    assert_eq!(delays.output, ms(20));
}

#[test]
fn one_turn_reports_each_scripted_delay_as_its_row() {
    let clock = ManualClock::new();
    let turns = vec![BenchTurn::new(script("hello there"), delays(250))];
    let run = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &clock,
    ))
    .unwrap();

    assert_eq!(run.traces.len(), 1);
    let trace = &run.traces[0];
    assert_eq!(trace.row(LatencyRow::Endpointing), Some(ms(300)));
    assert_eq!(trace.row(LatencyRow::SttFinal), Some(ms(40)));
    assert_eq!(trace.row(LatencyRow::MidFirstToken), Some(ms(250)));
    assert_eq!(trace.row(LatencyRow::TtsFirstAudio), Some(ms(120)));
    assert_eq!(trace.row(LatencyRow::Total), Some(ms(730)));
    assert_eq!(trace.mark(Mark::SpeculationStart), None);
    assert_eq!(run.agent_text, vec!["echo: hello there".to_string()]);
}

#[test]
fn ten_turns_give_nearest_rank_percentiles_per_row() {
    let clock = ManualClock::new();
    let turns: Vec<_> = (1..=10)
        .map(|i| BenchTurn::new(script(&format!("turn {i}")), delays(i * 100)))
        .collect();
    let run = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &clock,
    ))
    .unwrap();

    let mid = run.report.row(LatencyRow::MidFirstToken).unwrap();
    assert_eq!(mid.samples, 10);
    assert_eq!(mid.incomplete, 0);
    assert_eq!(mid.p50, Some(ms(500)));
    assert_eq!(mid.p90, Some(ms(900)));
    let total = run.report.row(LatencyRow::Total).unwrap();
    assert_eq!(total.p50, Some(ms(480 + 500)));
    assert_eq!(total.p90, Some(ms(480 + 900)));
    let endpointing = run.report.row(LatencyRow::Endpointing).unwrap();
    assert_eq!(endpointing.p50, Some(ms(300)));
    assert_eq!(endpointing.p90, Some(ms(300)));
}

#[test]
fn the_same_conversation_replays_to_the_same_report() {
    let turns: Vec<_> = (1..=11)
        .map(|i| BenchTurn::new(script("again"), delays(i * 37)))
        .collect();
    let first = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &ManualClock::new(),
    ))
    .unwrap();
    let second = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &ManualClock::new(),
    ))
    .unwrap();
    assert_eq!(first.report, second.report);
    assert_eq!(first.report.to_string(), second.report.to_string());
}

#[test]
fn turns_never_overlap_in_time() {
    let clock = ManualClock::new();
    let turns = vec![
        BenchTurn::new(script("one"), delays(100)),
        BenchTurn::new(script("two"), delays(100)),
    ];
    let run = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &clock,
    ))
    .unwrap();
    let first_end = run.traces[0].mark(Mark::FirstSpeakerSample).unwrap();
    let second_start = run.traces[1].mark(Mark::SpeechEnd).unwrap();
    assert!(second_start >= first_end);
    assert_eq!(
        clock.now(),
        run.traces[1].mark(Mark::FirstSpeakerSample).unwrap()
    );
}

#[test]
fn a_turn_without_a_final_leaves_later_stages_incomplete_and_the_run_goes_on() {
    let clock = ManualClock::new();
    let turns = vec![
        BenchTurn::new(
            vec![SttEvent::SpeechStarted, SttEvent::SpeechStopped],
            delays(100),
        ),
        BenchTurn::new(script("next"), delays(100)),
    ];
    let run = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &clock,
    ))
    .unwrap();

    let first = &run.traces[0];
    assert_eq!(first.row(LatencyRow::Endpointing), Some(ms(300)));
    assert_eq!(first.row(LatencyRow::SttFinal), None);
    assert_eq!(first.mark(Mark::MidRequest), None);
    assert_eq!(first.row(LatencyRow::Total), None);
    let stt = run.report.row(LatencyRow::SttFinal).unwrap();
    assert_eq!((stt.samples, stt.incomplete), (1, 1));
    let total = run.report.row(LatencyRow::Total).unwrap();
    assert_eq!((total.samples, total.incomplete), (1, 1));
}

#[test]
fn a_mid_that_never_answers_is_incomplete_and_tts_never_starts() {
    let clock = ManualClock::new();
    let turns = vec![BenchTurn::new(script("anyone?"), delays(100))];
    let run = block_on(run_benchmark(
        &turns,
        &SilentMid,
        &ScriptedTts::new(),
        &clock,
    ))
    .unwrap();

    let trace = &run.traces[0];
    assert!(trace.mark(Mark::MidRequest).is_some());
    assert_eq!(trace.row(LatencyRow::MidFirstToken), None);
    assert_eq!(trace.mark(Mark::TtsRequest), None);
    let mid = run.report.row(LatencyRow::MidFirstToken).unwrap();
    assert_eq!((mid.samples, mid.incomplete), (0, 1));
    let tts = run.report.row(LatencyRow::TtsFirstAudio).unwrap();
    assert_eq!((tts.samples, tts.incomplete), (0, 0));
    assert_eq!(run.agent_text, vec![String::new()]);
}

#[test]
fn a_turn_without_speech_end_has_no_rows_from_it() {
    let clock = ManualClock::new();
    let turns = vec![BenchTurn::new(
        vec![
            SttEvent::SpeechStarted,
            SttEvent::Final {
                text: "cut off".into(),
                start_ms: 0,
                end_ms: 100,
            },
        ],
        delays(100),
    )];
    let run = block_on(run_benchmark(
        &turns,
        &EchoMid::new(),
        &ScriptedTts::new(),
        &clock,
    ))
    .unwrap();
    let trace = &run.traces[0];
    assert_eq!(trace.mark(Mark::SpeechEnd), None);
    assert_eq!(trace.row(LatencyRow::Endpointing), None);
    let total = run.report.row(LatencyRow::Total).unwrap();
    assert_eq!((total.samples, total.incomplete), (0, 0));
}

#[test]
fn no_turns_give_an_empty_report() {
    let run = block_on(run_benchmark(
        &[],
        &EchoMid::new(),
        &ScriptedTts::new(),
        &ManualClock::new(),
    ))
    .unwrap();
    assert!(run.traces.is_empty());
    assert!(run.report.rows().iter().all(|row| row.samples == 0));
}

#[test]
fn an_audio_mid_is_unsupported_for_now() {
    let turns = vec![BenchTurn::new(script("hi"), delays(100))];
    let result = block_on(run_benchmark(
        &turns,
        &LoopbackAudioMid::new(),
        &ScriptedTts::new(),
        &ManualClock::new(),
    ));
    assert!(matches!(result, Err(Error::Unsupported(_))));
}
