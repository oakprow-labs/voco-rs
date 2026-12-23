mod support;

use std::sync::{Arc, Mutex};

use futures::StreamExt;
use futures::stream::BoxStream;
use support::*;
use voco_audio::{AudioEngine, DeviceConfig, EngineConfig, FakeDevice};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, LatencyRow, Mark,
    ScriptedStt, SttEvent, TextKind, TurnId,
};
use voco_engine::{EngineEvent, EngineOptions, EngineStage, TurnOutcome};
use voco_vad::{EndpointerConfig, HoldConfig, Vad, VadError};

const T0: TurnId = TurnId(0);

#[tokio::test(start_paused = true)]
async fn an_utterance_becomes_a_transcript() {
    let out = Setup::default().run(5000).await;
    let (ended, _, outcome, trace) = out.turns().remove(0);
    let text = "hi".to_owned();
    assert_eq!(
        out.events,
        [
            (1100, EngineEvent::TurnStarted { turn_id: T0 }),
            (
                2650,
                EngineEvent::Transcript {
                    turn_id: T0,
                    kind: TextKind::Final,
                    text
                }
            ),
            (
                ended,
                EngineEvent::TurnEnded {
                    turn_id: T0,
                    outcome,
                    trace: Some(trace)
                }
            ),
        ]
    );
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.history(), [("hi", false)]);
    assert_eq!(row(&trace, LatencyRow::Endpointing), Some(600));
    assert_eq!(row(&trace, LatencyRow::SttFinal), Some(50));
}

#[tokio::test(start_paused = true)]
async fn two_utterances_get_one_run_each_and_their_own_audio() {
    let lengths = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&lengths);
    let stt = stt(move |_, audio| {
        let log = Arc::clone(&log);
        let heard_all = async move {
            let samples: Vec<f32> = audio
                .flat_map(|f| futures::stream::iter(f.samples))
                .collect()
                .await;
            log.lock().unwrap().push(samples);
            T0
        };
        timed(heard_all, vec![(50, Ok(heard("hi")))])
    });
    let out = Setup {
        stt: stt.clone(),
        speech: vec![(1000, 2000), (5000, 5500)],
        ..Setup::default()
    }
    .run(9000)
    .await;
    let ids: Vec<_> = out.turns().iter().map(|t| (t.1, t.2.clone())).collect();
    assert_eq!(
        ids,
        [(0, TurnOutcome::Completed), (1, TurnOutcome::Completed)]
    );
    assert_eq!(out.history(), [("hi", false), ("hi", false)]);
    assert_eq!((stt.runs.started(), stt.runs.live()), (2, 0));
    let lengths = lengths.lock().unwrap();
    // 300 ms before the speech, the speech, and the 600 ms of silence that ended the turn.
    assert_eq!(lengths[0].len(), 1900 * 16);
    assert_eq!(lengths[1].len(), 1400 * 16);
    assert_eq!(lengths[0].iter().position(|s| *s > 0.1), Some(300 * 16));
}

#[tokio::test(start_paused = true)]
async fn silence_starts_no_turn() {
    let stt = answering_stt("hi");
    let out = Setup {
        stt: stt.clone(),
        speech: vec![],
        ..Setup::default()
    }
    .run(60_000)
    .await;
    assert!(out.events.is_empty());
    assert_eq!(stt.runs.started(), 0);
}

#[tokio::test(start_paused = true)]
async fn speech_counts_from_exactly_the_minimum() {
    for (length, turns) in [(90, 0), (100, 1), (110, 1)] {
        let out = Setup {
            speech: vec![(1000, 1000 + length)],
            ..Setup::default()
        }
        .run(5000)
        .await;
        assert_eq!(out.turns().len(), turns, "{length} ms");
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_joins_only_if_new_speech_is_confirmed_by_the_end_of_the_hold() {
    // The hold is 600 ms and speech takes 100 ms to confirm.
    for (pause, turns) in [(490, 1), (500, 1), (510, 2)] {
        let out = Setup {
            stt: stt(|_, audio| timed(drained(audio), vec![(0, Ok(heard("hi")))])),
            speech: vec![(1000, 1500), (1500 + pause, 2500 + pause)],
            ..Setup::default()
        }
        .run(6000)
        .await;
        assert_eq!(out.turns().len(), turns, "{pause} ms");
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_utterance_is_ended_at_the_limit() {
    for (limit, decided) in [(2000, 3000), (1990, 2990)] {
        let out = Setup {
            options: options().with_max_utterance(ms(limit)),
            speech: vec![(1000, 8000)],
            ..Setup::default()
        }
        .run(4000)
        .await;
        let trace = out.turns()[0].3;
        let at = trace.mark(Mark::EndpointDecision).unwrap();
        assert_eq!(at, ms(decided));
        assert_eq!(row(&trace, LatencyRow::Endpointing), Some(0));
    }
}

#[tokio::test(start_paused = true)]
async fn the_transcript_and_the_hint_set_the_hold() {
    let hinted = |p| {
        vec![
            (0, Ok(partial("so"))),
            (0, Ok(SttEvent::EndOfTurnHint { p })),
        ]
    };
    for (events, hold) in [
        (vec![(0, Ok(partial("Stop.")))], 320),
        (vec![(0, Ok(partial("I want to go and")))], 3000),
        (hinted(0.9), 320),
        (hinted(0.1), 3000),
    ] {
        let stt = stt(move |_, audio| {
            let early = timed(async { T0 }, events.clone());
            let last = drained(audio).into_stream_of(Event::new(T0, 9, heard("x")));
            early.chain(last).boxed()
        });
        let out = Setup {
            stt,
            ..Setup::default()
        }
        .run(9000)
        .await;
        assert_eq!(row(&out.turns()[0].3, LatencyRow::Endpointing), Some(hold));
    }
}

trait IntoStreamOf: Sized {
    fn into_stream_of(self, event: Event<SttEvent>) -> EventStream<SttEvent>;
}

impl<F: Future<Output = TurnId> + Send + 'static> IntoStreamOf for F {
    fn into_stream_of(self, event: Event<SttEvent>) -> EventStream<SttEvent> {
        futures::stream::once(async move {
            self.await;
            Ok(event)
        })
        .boxed()
    }
}

#[tokio::test(start_paused = true)]
async fn a_hint_is_forgotten_when_the_user_goes_on() {
    let stt = stt(|_, audio| {
        let hint = vec![(0, Ok(SttEvent::EndOfTurnHint { p: 0.1 }))];
        let last = drained(audio).into_stream_of(Event::new(T0, 9, heard("x")));
        timed(async { T0 }, hint).chain(last).boxed()
    });
    let out = Setup {
        stt,
        speech: vec![(1000, 1500), (1900, 2500)],
        ..Setup::default()
    }
    .run(9000)
    .await;
    assert_eq!(out.turns().len(), 1);
    assert_eq!(row(&out.turns()[0].3, LatencyRow::Endpointing), Some(600));
}

#[tokio::test(start_paused = true)]
async fn finals_sent_while_the_user_speaks_are_parts_of_one_utterance() {
    let ends_with = |last: Vec<(u64, Result<SttEvent, Error>)>| {
        stt(move |_, audio| {
            let early = timed(
                async { T0 },
                vec![(0, Ok(heard("One."))), (0, Ok(partial("tw")))],
            );
            let late = timed(drained(audio), last.clone())
                .map(|e| e.map(|e| Event::new(T0, e.seq + 2, e.kind)));
            early.chain(late).boxed()
        })
    };
    for (stt, text) in [
        (ends_with(vec![(20, Ok(heard("Two.")))]), "One. Two."),
        (ends_with(vec![]), "One."),
    ] {
        let out = Setup {
            stt,
            ..Setup::default()
        }
        .run(6000)
        .await;
        assert_eq!(out.history()[0], (text, false));
        assert!(out.events.contains(&(
            1100,
            EngineEvent::Transcript {
                turn_id: T0,
                kind: TextKind::Partial,
                text: "One. tw".into()
            }
        )));
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_transcript_ends_the_turn() {
    for events in [vec![], vec![(10, Ok(heard(" ")))]] {
        let out = Setup {
            stt: stt(move |_, audio| timed(drained(audio), events.clone())),
            ..Setup::default()
        }
        .run(5000)
        .await;
        assert_eq!(out.outcomes(), [TurnOutcome::NoSpeech]);
        assert!(out.history().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_stage_that_ignores_the_audio_and_ends_early_is_heard() {
    let out = Setup {
        stt: Arc::new(ScriptedStt::new(TurnId(5), vec![heard("hello")])),
        speech: vec![(1000, 2000), (5000, 6000)],
        ..Setup::default()
    }
    .run(9000)
    .await;
    assert_eq!(out.history(), [("hello", false), ("hello", false)]);
}

struct OddVad(u32);

impl Vad for OddVad {
    fn sample_rate(&self) -> u32 {
        self.0
    }
    fn frame_len(&self) -> usize {
        80
    }
    fn process(&mut self, _: &[f32]) -> Result<f32, VadError> {
        Ok(0.0)
    }
    fn reset(&mut self) {}
}

#[test]
fn a_detector_stage_or_setting_that_cannot_work_is_refused() {
    let refused = |stt: Arc<dyn voco_core::Stt>, rate, options| {
        build(stt, OddVad(rate), options)
            .err()
            .map(|e| matches!(e, Error::Unsupported(_)))
    };
    let good = || answering_stt("hi");
    let plain = EngineOptions::default;
    assert_eq!(refused(good(), 16_000, plain()), None);
    assert_eq!(refused(good(), 8_000, plain()), Some(true));

    let hears = |rates| {
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(rates)
    };
    for (caps, expected) in [
        (hears(vec![8_000, 16_000]), None),
        (hears(vec![24_000]), Some(true)),
        (hears(vec![]).takes_audio(false), Some(true)),
        (hears(vec![]).emits_text(false), Some(true)),
    ] {
        assert_eq!(refused(Arc::new(OtherStt(caps)), 16_000, plain()), expected);
    }

    for (pre_roll, expected) in [(0, None), (5000, None), (5001, Some(true))] {
        let options = plain().with_pre_roll(ms(pre_roll));
        assert_eq!(refused(good(), 16_000, options), expected);
    }

    let zero = ms(0);
    for bad in [
        plain().with_stt_limit(zero),
        plain().with_capture_limit(zero),
        plain().with_max_utterance(zero),
        plain().with_endpointer(EndpointerConfig::default().with_threshold(2.0)),
        plain().with_hold(HoldConfig::default().with_base_hold(zero)),
    ] {
        assert_eq!(refused(good(), 16_000, bad), Some(true));
    }
}

struct OtherStt(Capabilities);

impl voco_core::Stt for OtherStt {
    fn capabilities(&self) -> Capabilities {
        self.0.clone()
    }
    fn run(&self, _: BoxStream<'static, AudioFrame>, _: CancelToken) -> EventStream<SttEvent> {
        hang()
    }
}

#[tokio::test(start_paused = true)]
async fn the_running_engine_can_move_to_another_thread() {
    fn sendable<T: Send>(value: T) -> T {
        value
    }
    let mut device = FakeDevice::new(DeviceConfig::default());
    let mut audio = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let mut engine = build(answering_stt("hi"), LoudVad, EngineOptions::default()).unwrap();
    let stop = CancelToken::new();
    stop.cancel();
    let history = sendable(engine.run(&mut audio, &stop, |_| {})).await;
    assert!(history.unwrap().is_empty());
}

fn stt_failed(text: &str) -> TurnOutcome {
    TurnOutcome::Failed {
        stage: EngineStage::Stt,
        error: backend(text),
    }
}

/// The user speaks twice; the first turn goes wrong and the second must not.
fn twice() -> Setup {
    Setup {
        speech: vec![(1000, 2000), (12_000, 13_000)],
        options: options()
            .with_stt_limit(ms(1000))
            .with_capture_limit(ms(700)),
        ..Setup::default()
    }
}

async fn first_fails(setup: Setup, first: TurnOutcome) -> Outcome {
    let out = setup.run(17_000).await;
    assert_eq!(out.outcomes(), [first, TurnOutcome::Completed]);
    out
}

fn stt_first(
    first: impl Fn(BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> + Send + Sync + 'static,
) -> Setup {
    Setup {
        stt: stt(move |n, audio| match n {
            0 => first(audio),
            _ => timed(drained(audio), vec![(50, Ok(heard("again")))]),
        }),
        ..twice()
    }
}

#[tokio::test(start_paused = true)]
async fn an_stt_error_ends_only_its_turn() {
    let while_speaking = stt_first(|_| timed(async { TurnId(0) }, vec![(300, Err(backend("x")))]));
    let out = first_fails(while_speaking, stt_failed("x")).await;
    assert!(out.turns()[0].0 <= 1410);
    let after = stt_first(|audio| timed(drained(audio), vec![(10, Err(backend("y")))]));
    first_fails(after, stt_failed("y")).await;
}

#[tokio::test(start_paused = true)]
async fn an_stt_that_never_answers_is_dropped_at_the_limit() {
    let setup = stt_first(|audio| {
        timed::<SttEvent>(drained(audio), vec![])
            .chain(hang())
            .boxed()
    });
    let out = first_fails(setup, timed_out(EngineStage::Stt, 1000)).await;
    assert_eq!(out.turns()[0].0, 3600);
    for (delay, ok) in [(990, true), (1010, false)] {
        let setup = stt_first(move |audio| timed(drained(audio), vec![(delay, Ok(heard("late")))]));
        let out = setup.run(9000).await;
        assert_eq!(out.outcomes()[0] == TurnOutcome::Completed, ok, "{delay}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_stt_that_stops_reading_falls_behind() {
    let out = Setup {
        stt: stt(|_, audio| {
            futures::stream::pending()
                .inspect(move |_: &Result<_, _>| _ = &audio)
                .boxed()
        }),
        speech: vec![(1000, 9000)],
        ..Setup::default()
    }
    .run(10_000)
    .await;
    let turns = out.turns();
    assert_eq!(turns.len(), 1);
    assert!(matches!(
        turns[0].2,
        TurnOutcome::Failed {
            stage: EngineStage::Stt,
            ..
        }
    ));
    assert!((6100..=6120).contains(&turns[0].0), "{}", turns[0].0);
}

#[tokio::test(start_paused = true)]
async fn a_microphone_that_stops_ends_the_turn_at_the_limit() {
    let out = Setup {
        device_dies: 1500,
        ..twice()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [timed_out(EngineStage::Capture, 700)]);
    let at = out.turns()[0].0;
    assert!((2190..=2210).contains(&at), "{at}");
}

fn broken_samples(index: u64) -> f32 {
    match index / 16 {
        1500..2000 | 5000..5500 => f32::NAN,
        1000..3000 | 7000..8000 => 0.5,
        _ => 0.0,
    }
}

#[tokio::test(start_paused = true)]
async fn a_detector_error_is_reported_once_and_ends_a_turn_it_hits() {
    let out = Setup {
        input: Some(broken_samples),
        ..Setup::default()
    }
    .run(11_000)
    .await;
    let outcomes = out.outcomes();
    assert_eq!(outcomes.len(), 2, "{outcomes:?}");
    assert!(matches!(
        outcomes[0],
        TurnOutcome::Failed {
            stage: EngineStage::Vad,
            ..
        }
    ));
    assert_eq!(outcomes[1], TurnOutcome::Completed);
    let reports: Vec<_> = out
        .events
        .iter()
        .filter(|(_, e)| matches!(e, EngineEvent::VadFailed { .. }))
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(reports, [5010]);
}

/// A moment in the default turn, and the turns that have started by then.
const STAGES: [(&str, u64, usize); 5] = [
    ("listening", 500, 0),
    ("speech not yet confirmed", 1050, 0),
    ("the user speaking", 1500, 1),
    ("the hold", 2400, 1),
    ("the transcript", 2620, 1),
];

#[tokio::test(start_paused = true)]
async fn stopping_while_listening_is_prompt_and_leaves_nothing_running() {
    for (stage, at, turns) in STAGES {
        let stt = answering_stt("hi");
        let setup = Setup {
            stt: stt.clone(),
            ..Setup::default()
        };
        let out = setup.run(at).await;
        assert_eq!(out.outcomes(), vec![TurnOutcome::Stopped; turns], "{stage}");
        assert_eq!((stt.runs.started(), stt.runs.live()), (turns, 0), "{stage}");
        assert!(stt.runs.all_cancelled(), "{stage}");
        assert!(out.history().is_empty(), "{stage}");
    }
}

#[tokio::test(start_paused = true)]
async fn dropping_the_run_while_listening_leaves_nothing_running() {
    for (stage, at, turns) in STAGES {
        let stt = answering_stt("hi");
        let setup = Setup {
            stt: stt.clone(),
            ..Setup::default()
        };
        let out = setup.run_until(None, at).await;
        assert_eq!(out.ended_ms, at, "{stage}");
        assert_eq!((stt.runs.started(), stt.runs.live()), (turns, 0), "{stage}");
        assert!(stt.runs.all_cancelled(), "{stage}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_engine_stopped_before_it_starts_does_nothing() {
    let stt = answering_stt("hi");
    let out = Setup {
        stt: stt.clone(),
        ..Setup::default()
    }
    .run(0)
    .await;
    assert!(out.events.is_empty());
    assert_eq!(stt.runs.started(), 0);
}

#[tokio::test]
async fn a_stage_that_never_pauses_cannot_hold_up_a_stop() {
    let flooding = stt(|_, _| {
        futures::stream::iter(0..)
            .map(|seq| Ok(Event::new(T0, seq, SttEvent::SpeechStarted)))
            .boxed()
    });
    let out = Setup {
        stt: flooding.clone(),
        speech: vec![(10, 10_000)],
        options: options().with_endpointer(EndpointerConfig::default().with_min_speech(ms(20))),
        ..Setup::default()
    }
    .run_until(Some(300), 20_000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    assert_eq!(flooding.runs.live(), 0);
    assert!(out.ended_ms < 5000, "{}", out.ended_ms);
}
