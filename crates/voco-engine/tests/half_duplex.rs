//! What only the half-duplex engine does: it ignores the microphone from the end of the user's
//! turn until the reply has played. The tests in the other files hold for both engines.
mod support;

use std::sync::{Arc, Mutex};

use futures::StreamExt;
use support::*;
use voco_core::{ScriptedStt, TurnId};
use voco_engine::{EngineEvent, TurnOutcome};

const T0: TurnId = TurnId(0);

#[tokio::test(start_paused = true)]
async fn the_microphone_is_ignored_until_the_listen_delay_after_the_reply() {
    for delay in [0, 200, 400] {
        let out = Setup {
            options: options().with_listen_delay(ms(delay)),
            speech: vec![(1000, 2000), (2700, 5000)],
            ..talking()
        }
        .run(8000)
        .await;
        let ended = out.turns()[0].0;
        // Speech takes 100 ms to confirm, counted from the first tick that listens again.
        let again = ended + delay.max(10) + 90;
        assert_eq!(out.starts(), [1100, again], "{delay}");
    }
    let during = Setup {
        speech: vec![(1000, 2000), (2700, 3250)],
        ..talking()
    };
    assert_eq!(during.run(7000).await.starts(), [1100]);
}

#[tokio::test(start_paused = true)]
async fn an_endless_listen_delay_hears_one_turn() {
    let out = Setup {
        options: options().with_listen_delay(std::time::Duration::MAX),
        speech: vec![(1000, 2000), (5000, 6000)],
        ..talking()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
}

#[tokio::test(start_paused = true)]
async fn the_microphone_is_ignored_after_a_failed_reply_that_was_heard() {
    // The voice fails 1.5 s after its phrase, or at once and unheard.
    for (phrases, delay) in [(1, 200), (0, 0)] {
        let out = Setup {
            tts: fails_late(phrases, RATE),
            speech: vec![(1000, 2000), (2700, 6000)],
            ..talking()
        }
        .run(6000)
        .await;
        let ended = out.turns()[0].0;
        // Speech takes 100 ms to confirm.
        let again = ended + delay + 90;
        assert!((again..=again + 10).contains(&out.starts()[1]), "{phrases}");
    }
}

#[tokio::test(start_paused = true)]
async fn talk_during_a_reply_is_not_part_of_the_next_utterance() {
    let lengths = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&lengths);
    let counting = stt(move |_, audio| {
        let log = Arc::clone(&log);
        let count = async move {
            let samples = audio
                .fold(0, |n, f| async move { n + f.samples.len() })
                .await;
            log.lock().unwrap().push(samples / 16);
            T0
        };
        timed(count, vec![(50, Ok(heard("hi")))])
    });
    // More audio arrives during the reply than the capture queue holds.
    let out = Setup {
        stt: counting,
        speech: vec![(1000, 2000), (2900, 4000), (6000, 6500)],
        burst: Some((2900, 2010)),
        ..talking()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
    assert_eq!(*lengths.lock().unwrap(), [1900, 1400]);
    let lost = |e: &EngineEvent| matches!(e, EngineEvent::CaptureLost { .. });
    assert!(!out.events.iter().any(|(_, e)| lost(e)));
}

#[tokio::test(start_paused = true)]
async fn talk_during_a_slow_transcript_is_ignored() {
    let lengths = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&lengths);
    let slow = stt(move |_, audio| {
        let log = Arc::clone(&log);
        let count = async move {
            let samples = audio
                .fold(0, |n, f| async move { n + f.samples.len() })
                .await;
            log.lock().unwrap().push(samples / 16);
            T0
        };
        timed(count, vec![(1500, Ok(heard("hi")))])
    });
    let out = Setup {
        stt: slow,
        speech: vec![(1000, 2000), (2700, 3300), (5000, 5500)],
        ..Setup::default()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
    assert_eq!(out.starts(), [1100, 5100]);
    assert_eq!(*lengths.lock().unwrap(), [1900, 1400]);
}

#[tokio::test(start_paused = true)]
async fn talk_not_yet_read_when_the_transcript_comes_is_ignored() {
    for result in [Ok(heard("hi")), Err(backend("x"))] {
        let out = Setup {
            stt: stt(move |_, audio| timed(drained(audio), vec![(45, result.clone())])),
            speech: vec![(1000, 2000), (2650, 3150)],
            burst: Some((2645, 500)),
            ..Setup::default()
        }
        .run(6000)
        .await;
        assert_eq!(out.starts(), [1100]);
    }
}

#[tokio::test(start_paused = true)]
async fn audio_lost_while_the_microphone_is_ignored_does_not_matter() {
    let out = Setup {
        stt: stt(|_, audio| timed(drained(audio), vec![(500, Ok(heard("hi")))])),
        burst: Some((2700, TOO_MUCH)),
        ..Setup::default()
    }
    .run(6000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.capture_lost(), []);
}

#[tokio::test(start_paused = true)]
async fn speech_past_the_longest_utterance_goes_on_in_new_turns() {
    let early = Arc::new(ScriptedStt::new(T0, vec![heard("hello")]));
    let stages: [(Arc<dyn voco_core::Stt>, _); 2] = [(answering_stt("hi"), 3050), (early, 3000)];
    for (stt, transcribed) in stages {
        let out = Setup {
            stt,
            options: options().with_max_utterance(ms(2000)),
            speech: vec![(1000, 8000)],
            ..Setup::default()
        }
        .run(11_000)
        .await;
        assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 4]);
        assert_eq!(out.transcripts(0).last().unwrap().0, transcribed);
        // Each turn begins with the speech after the one before, which takes 100 ms to confirm.
        let ends = out.turns().into_iter().map(|turn| turn.0 + 100);
        let expected: Vec<_> = std::iter::once(1100).chain(ends).take(4).collect();
        assert_eq!(out.starts(), expected);
    }
}
