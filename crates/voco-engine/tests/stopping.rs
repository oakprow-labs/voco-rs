mod support;

use std::sync::Arc;

use futures::StreamExt;
use support::*;
use voco_core::{Event, TurnId};
use voco_engine::TurnOutcome;

/// A moment in the default turn, and the turns that have started by then.
const STAGES: [(&str, u64, usize); 5] = [
    ("the user speaking", 1500, 1),
    ("the transcript", 2620, 1),
    ("the middle", 2700, 1),
    ("the voice", 2840, 1),
    ("playback", 2950, 1),
];

struct Fakes {
    stt: Arc<FakeStt>,
    mid: Arc<FakeMid>,
    tts: Arc<FakeTts>,
}

impl Fakes {
    fn new() -> Self {
        Self {
            stt: answering_stt("hi"),
            mid: replying_mid(),
            tts: speaking_tts(),
        }
    }
    fn setup(&self) -> Setup {
        Setup {
            stt: self.stt.clone(),
            mid: self.mid.clone(),
            tts: self.tts.clone(),
            ..Setup::default()
        }
    }
    fn assert_nothing_runs(&self, stage: &str) {
        for runs in [&self.stt.runs, &self.mid.runs, &self.tts.runs] {
            assert_eq!(runs.live(), 0, "{stage}");
            assert!(runs.all_cancelled(), "{stage}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn stopping_at_any_stage_is_prompt_and_leaves_nothing_running() {
    for (stage, at, turns) in STAGES {
        let fakes = Fakes::new();
        let out = fakes.setup().run(at).await;
        assert_eq!(out.outcomes(), vec![TurnOutcome::Stopped; turns], "{stage}");
        fakes.assert_nothing_runs(stage);
        assert!(out.playback.is_empty(), "{stage}");
        assert_eq!(out.history().len(), usize::from(at > 2650), "{stage}");
    }
}

#[tokio::test(start_paused = true)]
async fn dropping_the_run_at_any_stage_leaves_nothing_running() {
    for (stage, at, _) in STAGES {
        let fakes = Fakes::new();
        let out = fakes.setup().run_until(Stop::Never, at).await;
        assert_eq!(out.ended_ms, at, "{stage}");
        fakes.assert_nothing_runs(stage);
        assert!(out.playback.is_empty(), "{stage}");
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_more_is_heard_after_a_stop() {
    let out = Fakes::new().setup().run(2950).await;
    // The device takes 10 ms of the reply at 2885 ms and at every tenth millisecond after it.
    // The stop is noticed at 2950 ms, after seven of them; it then runs on for 500 ms.
    assert_eq!(out.loud(), 7 * 160);
}

#[tokio::test]
async fn a_middle_that_never_pauses_cannot_hold_up_a_stop() {
    let flooding = mid(|_, _| {
        futures::stream::iter(0..)
            .map(|seq| Ok(Event::new(TurnId(0), seq, delta(""))))
            .boxed()
    });
    let out = Setup {
        mid: flooding.clone(),
        speech: vec![(10, 210)],
        options: options()
            .with_endpointer(
                voco_vad::EndpointerConfig::default()
                    .with_min_speech(ms(20))
                    .with_min_silence(ms(20)),
            )
            .with_hold(
                voco_vad::HoldConfig::default()
                    .with_shortened_hold(ms(20))
                    .with_base_hold(ms(20)),
            ),
        ..Setup::default()
    }
    .run_until(Stop::At(600), 20_000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    assert_eq!(flooding.runs.live(), 0);
    assert!(out.ended_ms < 5000, "{}", out.ended_ms);
}
