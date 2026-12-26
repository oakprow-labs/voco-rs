mod support;

use std::sync::Arc;

use futures::StreamExt;
use support::*;
use voco_core::{CancelToken, Event, TurnId};
use voco_engine::TurnOutcome;

/// A moment in the default turn, and the turns that have started by then.
const STAGES: [(&str, u64, usize); 6] = [
    ("the user speaking", 1500, 1),
    ("the transcript", 2620, 1),
    ("the middle", 2700, 1),
    ("the voice", 2840, 1),
    ("playback", 2950, 1),
    ("the listen delay", 3250, 1),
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
        let outcome = if stage == "the listen delay" {
            TurnOutcome::Completed
        } else {
            TurnOutcome::Stopped
        };
        assert_eq!(out.outcomes(), vec![outcome; turns], "{stage}");
        fakes.assert_nothing_runs(stage);
        assert!(out.playback.is_empty(), "{stage}");
        let entries = [2650, 2985].iter().filter(|from| at >= **from).count();
        assert_eq!(out.history().len(), entries, "{stage}");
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
    // The device takes 10 ms of the reply at 2885 ms and at every tenth millisecond after it.
    // The end is noticed at 2950 ms, after seven of them; it then runs on for 500 ms.
    let (stopped, dropped) = (Fakes::new(), Fakes::new());
    assert_eq!(stopped.setup().run(2950).await.loud(), 7 * 160);
    let out = dropped.setup().run_until(Stop::Never, 2950).await;
    assert_eq!(out.loud(), 7 * 160);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_every_queue_is_full_is_prompt_and_silent() {
    for drops in [false, true] {
        let tts = tts(|_, input| {
            voice(input, 0, 2 * RATE as usize, RATE)
                .chain(hang())
                .boxed()
        });
        let words = "One two three. ".repeat(100);
        let mid = mid(move |_, input| timed(asked(input), vec![(0, Ok(delta(&words)))]));
        let setup = Setup {
            mid: mid.clone(),
            tts: tts.clone(),
            ..Setup::default()
        };
        let out = if drops {
            setup.run_until(Stop::Never, 4000).await
        } else {
            setup.run(4000).await
        };
        // The device has played from 2655 ms on.
        assert_eq!(out.loud(), 135 * 160, "{drops}");
        assert!(out.playback.is_empty());
        assert_eq!((mid.runs.live(), tts.runs.live()), (0, 0));
        assert!(mid.runs.all_cancelled() && tts.runs.all_cancelled());
    }
}

#[tokio::test(start_paused = true)]
async fn audio_that_had_no_room_in_playback_is_not_counted_as_heard() {
    // Playback holds 3 s of the 5 s phrase, and the device plays all of it just before the stop.
    let out = Setup {
        tts: tts(|_, input| voice(input, 80, 5 * RATE as usize, RATE)),
        burst: Some((3505, 5000)),
        ..talking()
    }
    .run(3505)
    .await;
    assert!(out.loud() >= 3 * RATE as usize);
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    assert_eq!(out.history(), [("hi", false)]);
}

/// A stage that computes in its poll may give its result after the stop.
#[tokio::test(start_paused = true)]
async fn a_result_that_comes_with_the_stop_starts_no_other_stage() {
    let stop = CancelToken::new();
    let set = stop.clone();
    let fakes = Fakes {
        stt: stt(move |_, audio| {
            let set = set.clone();
            let end = futures::stream::poll_fn(move |_| {
                set.cancel();
                std::task::Poll::Ready(None)
            });
            timed(drained(audio), vec![(50, Ok(heard("hi")))])
                .chain(end)
                .boxed()
        }),
        ..Fakes::new()
    };
    let setup = Setup {
        stop,
        ..fakes.setup()
    };
    let out = setup.run_until(Stop::Never, 9000).await;
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    assert_eq!(fakes.mid.runs.started(), 0);
    assert!(out.history().is_empty());

    let stop = CancelToken::new();
    let set = stop.clone();
    let fakes = Fakes {
        mid: mid(move |_, input| {
            let set = set.clone();
            timed(asked(input), vec![(50, Ok(delta("Hello there. ")))])
                .inspect(move |_| set.cancel())
                .boxed()
        }),
        ..Fakes::new()
    };
    let setup = Setup {
        stop,
        ..fakes.setup()
    };
    let out = setup.run_until(Stop::Never, 9000).await;
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    assert_eq!(fakes.tts.runs.started(), 0);
    assert_eq!(out.history(), [("hi", false)]);
}

/// On the real clock: the paused one stands still while a stage is always ready.
#[tokio::test]
async fn a_middle_that_never_pauses_cannot_hold_up_a_stop() {
    let flooding = mid(|_, _| {
        futures::stream::iter(0..)
            .map(|seq| Ok(Event::new(TurnId(0), seq, delta(""))))
            .boxed()
    });
    let runs = flooding.runs.clone();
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
    .run_until(Stop::Once(Box::new(move || runs.started() > 0)), 60_000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    assert_eq!(flooding.runs.live(), 0);
}
