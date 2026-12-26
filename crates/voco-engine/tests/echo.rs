//! What sets the full-duplex engine apart: an echo canceller hears what the speaker plays and
//! cleans what the microphone captures before anyone listens to it.
mod support;

use futures::StreamExt;
use support::*;
use voco_aec::Reframer;
use voco_audio::{AudioEngine, DeviceConfig, EngineConfig, FakeDevice};
use voco_core::{CancelToken, Error, TtsOutput};
use voco_engine::{EngineEvent, EngineStage, FullDuplexEngine, TurnOutcome};
use voco_vad::EndpointerConfig;

/// `count` far-end frames, each followed by a captured one.
fn pairs(count: usize) -> String {
    "fc".repeat(count)
}

/// The canceller's calls between one reset and the next, as the number of pairs of frames.
fn stretches(log: &AecLog) -> Vec<usize> {
    let calls = log.calls();
    let mut stretches = calls.split('r');
    assert_eq!(stretches.next(), Some(""));
    stretches
        .map(|calls| {
            assert_eq!(calls, pairs(calls.len() / 2));
            calls.len() / 2
        })
        .collect()
}

/// Takes out a speaker that the microphone hears at full volume and at once.
fn subtracting() -> (FakeAec, AecLog) {
    FakeAec::new(|far, near| near - far)
}

fn copying() -> (FakeAec, AecLog) {
    FakeAec::new(|_, near| near)
}

fn loud(samples: &[f32]) -> usize {
    samples.iter().filter(|sample| sample.abs() > 0.1).count()
}

/// The events that no turn accounts for.
fn reports(out: &Outcome) -> Vec<(u64, EngineEvent)> {
    out.events
        .iter()
        .filter(|(_, event)| {
            matches!(
                event,
                EngineEvent::CaptureLost { .. } | EngineEvent::AecFailed { .. }
            )
        })
        .cloned()
        .collect()
}

fn refused() -> Error {
    backend("backend error: not a number")
}

#[tokio::test(start_paused = true)]
async fn both_sides_go_in_frame_by_frame_the_far_end_first() {
    // Silence counts too, and neither a reply nor a new turn starts the canceller afresh. The
    // burst brings five frames of each side at once.
    for (burst, count) in [(None, 898), (Some((2900, 50)), 902)] {
        let (aec, log) = copying();
        let out = Setup {
            aec: Some(aec),
            speech: vec![(1000, 2000), (5000, 5500)],
            burst,
            ..talking()
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
        assert_eq!(stretches(&log), [count]);
    }
}

#[tokio::test(start_paused = true)]
async fn the_agents_own_voice_is_taken_out() {
    // The user speaks until 2000 ms, and the 200 ms of the reply begin at 2885 ms or a little
    // later. The burst falls into the reply.
    for device_rate in [RATE, 44_100, 48_000] {
        for burst in [None, Some((2950, 70))] {
            // The engine stops for its own voice if it hears more of it than the minimum.
            for ((aec, log), own_voice, min_speech) in
                [(copying(), 3200, 300), (subtracting(), 0, 100)]
            {
                let out = Setup {
                    aec: Some(aec),
                    echo: 1.0,
                    device_rate,
                    burst,
                    options: options().with_endpointer(
                        EndpointerConfig::default().with_min_speech(ms(min_speech)),
                    ),
                    ..talking()
                }
                .run(5000)
                .await;
                assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
                assert_eq!(out.starts().len(), 1);
                let cleaned = log.cleaned();
                let (user, after) = cleaned.split_at(2500 * 16);
                assert!(loud(user).abs_diff(16_000) <= 2, "{device_rate}");
                assert!(loud(after).abs_diff(own_voice) <= 2, "{device_rate}");
                if own_voice == 0 {
                    assert!(after.iter().all(|sample| *sample == 0.0), "{device_rate}");
                }
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn only_cleaned_audio_is_listened_to() {
    // The microphone captures speech at 0.5, and what is over 0.1 counts as speech.
    let cases: [(Clean, _); 2] = [
        (|_, near| near / 10.0, None),
        (|_, near| near / 2.0, Some(0.25)),
    ];
    for (clean, heard) in cases {
        let (aec, _) = FakeAec::new(clean);
        let (stt, samples) = recording_stt();
        let out = Setup {
            aec: Some(aec),
            stt,
            ..Setup::default()
        }
        .run(5000)
        .await;
        assert_eq!(out.starts().len(), usize::from(heard.is_some()));
        let loudest = samples.lock().unwrap().iter().copied().reduce(f32::max);
        assert_eq!(loudest, heard);
    }
}

#[tokio::test(start_paused = true)]
async fn a_far_end_that_is_ahead_goes_in_as_early_as_it_can() {
    let periods = [(1, 1), (3, 1), (0, 2), (2, 0), (1, 3), (1, 1)];
    let (aec, log) = copying();
    let events = run_by_hand(&mut cleaning(aec), EngineConfig::default(), &periods).await;
    let calls = ["r", "fc", "fffc", "cc", "ff", "fccc", "fc"];
    assert_eq!(log.calls(), calls.concat());
    assert_eq!(events, []);
}

#[tokio::test(start_paused = true)]
async fn a_gap_in_the_far_end_while_nothing_is_captured_loses_no_speech() {
    let queues = EngineConfig::default().with_far_end_capacity_frames(1600);
    let (aec, log) = copying();
    let events = run_by_hand(&mut cleaning(aec), queues, &[(1, 1), (11, 0), (1, 1)]).await;
    assert_eq!(log.calls(), "rfcrfc");
    assert_eq!(events, []);
}

fn ramp(index: u64) -> f32 {
    if (16_000..32_000).contains(&index) {
        0.5 + (index % 4096) as f32 / 16_384.0
    } else {
        0.0
    }
}

#[tokio::test(start_paused = true)]
async fn no_sample_is_lost_or_repeated_at_any_frame_length() {
    // Audio that waits for the rest of a long frame has come all the same.
    let options = options().with_capture_limit(ms(100));
    for frame_len in [1, 100, 160, 441, 4000] {
        let (aec, log) = copying();
        let (stt, samples) = recording_stt();
        let out = Setup {
            aec: Some(aec.with_frames(RATE, frame_len)),
            stt,
            input: Some(ramp),
            options: options.clone(),
            ..Setup::default()
        }
        .run(6000)
        .await;
        assert_eq!(out.outcomes(), [TurnOutcome::Completed], "{frame_len}");
        let samples = samples.lock().unwrap();
        let begin = samples.iter().position(|sample| *sample > 0.0).unwrap();
        let spoken: Vec<_> = (16_000..32_000).map(ramp).collect();
        assert_eq!(samples[begin..][..16_000], spoken, "{frame_len}");
        assert_eq!(stretches(&log).len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn audio_from_before_the_run_does_not_reach_the_canceller() {
    // Both queues hold 2000 ms, so in the second case both have lost audio as well.
    for before in [1500, 3000] {
        let (aec, log) = copying();
        let out = Setup {
            aec: Some(aec),
            speech: vec![(0, before)],
            captured_before: before,
            ..Setup::default()
        }
        .run(1000)
        .await;
        assert!(out.events.is_empty(), "{:?}", out.events);
        assert_eq!(stretches(&log), [98]);
        assert_eq!(loud(&log.cleaned()), 0);
    }
}

#[tokio::test]
async fn each_run_starts_the_canceller_afresh() {
    let (aec, log) = copying();
    let mut engine = cleaning(aec);
    let mut device = FakeDevice::new(DeviceConfig::default());
    let mut audio = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let stop = CancelToken::new();
    stop.cancel();
    for _ in 0..2 {
        engine.run(&mut audio, &stop, |_| {}).await.unwrap();
    }
    assert_eq!(log.calls(), "rr");
}

/// One of the queues holds only 100 ms: the capture's, or the far end's.
fn small_queues() -> [EngineConfig; 2] {
    let queues = EngineConfig::default();
    [
        queues.with_capture_capacity_frames(1600),
        queues.with_far_end_capacity_frames(1600),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_gap_on_either_side_empties_both_and_starts_the_canceller_afresh() {
    let lost = TurnOutcome::Failed {
        stage: EngineStage::Capture,
        error: backend("1760 samples of audio were lost"),
    };
    let report = |at| (at, EngineEvent::CaptureLost { samples: 1760 });
    for queues in small_queues() {
        for (at, reported, outcome) in [
            // Between turns, while the user speaks, and while the agent does.
            (500, vec![report(510)], TurnOutcome::Completed),
            (1500, vec![], lost.clone()),
            (2950, vec![report(2960)], TurnOutcome::Completed),
        ] {
            for (length, fits) in [(100, true), (110, false)] {
                let (aec, log) = subtracting();
                let out = Setup {
                    aec: Some(aec),
                    echo: 1.0,
                    queues,
                    burst: Some((at, length)),
                    speech: vec![(1000, 2100)],
                    ..talking()
                }
                .run(5000)
                .await;
                let case = format!("{queues:?}, {length} ms at {at} ms");
                let expected = if fits {
                    (vec![], TurnOutcome::Completed)
                } else {
                    (reported.clone(), outcome.clone())
                };
                assert_eq!(reports(&out), expected.0, "{case}");
                assert_eq!(out.outcomes(), [expected.1], "{case}");
                // Nothing from before the end of the gap goes in after it.
                let before = at as usize / 10 - 1;
                let after = 498 - before - 1;
                let expected = if fits {
                    vec![498 + 9]
                } else {
                    vec![before, after]
                };
                assert_eq!(stretches(&log), expected, "{case}");
                // Out of step with the speaker, the canceller would leave the agent's voice in.
                let cleaned = log.cleaned();
                let quiet = cleaned.iter().rev().take(2000 * 16);
                assert!(quiet.into_iter().all(|sample| *sample == 0.0), "{case}");
            }
        }
    }
}

/// Counts the samples up to 4096 and around again, and speaks from 700 ms to 1700 ms.
fn counting(index: u64) -> f32 {
    let speech = if (700..1700).contains(&(index / 16)) {
        0.5
    } else {
        0.0
    };
    speech + (index % 4096) as f32 / 65_536.0
}

#[tokio::test(start_paused = true)]
async fn what_waits_for_a_whole_frame_is_lost_with_the_rest() {
    // The engine has read 7840 samples. 46 frames of 160 have been listened to, and the burst
    // brings 1760 more, up to 610 ms.
    let (stt, samples) = recording_stt();
    let out = Setup {
        aec: Some(copying().0.with_frames(RATE, 441)),
        stt,
        queues: small_queues()[0],
        burst: Some((500, 110)),
        input: Some(counting),
        ..Setup::default()
    }
    .run(5000)
    .await;
    let lost = 7840 - 46 * 160 + 1760;
    let report = (510, EngineEvent::CaptureLost { samples: lost });
    assert_eq!(reports(&out), [report]);
    let heard = samples.lock().unwrap();
    let count = |sample: &f32| (sample % 0.5 * 65_536.0) as u64;
    assert_eq!(count(&heard[0]), 610 * 16 % 4096);
    assert!(
        heard
            .windows(2)
            .all(|two| (count(&two[0]) + 1) % 4096 == count(&two[1]))
    );
}

#[tokio::test(start_paused = true)]
async fn a_far_end_that_waits_for_a_whole_frame_is_lost_too() {
    // The burst falls into the reply, which goes on after it. The engine has read 47040 samples
    // of each side, so 294 wait for the rest of a frame. Kept on one side only, they would put
    // the two out of step, and the end of the agent's voice would be left in.
    for queues in small_queues() {
        let (aec, log) = subtracting();
        let out = Setup {
            aec: Some(aec.with_frames(RATE, 441)),
            echo: 1.0,
            queues,
            burst: Some((2950, 110)),
            ..talking()
        }
        .run(5000)
        .await;
        assert_eq!(out.outcomes(), [TurnOutcome::Completed], "{queues:?}");
        assert_eq!(stretches(&log).len(), 2, "{queues:?}");
        let cleaned = log.cleaned();
        let after = &cleaned[2500 * 16..];
        assert!(after.iter().all(|sample| *sample == 0.0), "{queues:?}");
    }
}

fn broken(index: u64) -> f32 {
    match index / 16 {
        500..600 | 800..810 | 1500..2000 => f32::NAN,
        1000..3000 | 7000..8000 => 0.5,
        _ => 0.0,
    }
}

#[tokio::test(start_paused = true)]
async fn a_refused_capture_is_reported_once_and_ends_a_turn_it_hits() {
    let (aec, log) = copying();
    let out = Setup {
        aec: Some(aec),
        input: Some(broken),
        ..Setup::default()
    }
    .run(11_000)
    .await;
    let failed = TurnOutcome::Failed {
        stage: EngineStage::Aec,
        error: refused(),
    };
    assert_eq!(out.outcomes(), [failed, TurnOutcome::Completed]);
    // The rest of what the user was saying is not a new turn.
    assert_eq!(out.starts(), [1100, 7100]);
    let report = |at| (at, EngineEvent::AecFailed { error: refused() });
    assert_eq!(reports(&out), [report(510), report(810)]);
    let calls = log.calls();
    let good: Vec<_> = calls.split(&"fxr".repeat(10)).collect();
    assert_eq!(good[0], format!("r{}", pairs(49)));
    assert_eq!(calls.matches("fxr").count(), 10 + 1 + 50);
    assert_eq!(calls.matches('x').count(), 10 + 1 + 50);
}

#[tokio::test(start_paused = true)]
async fn a_refused_far_end_does_not_end_the_reply() {
    // The first reply is 200 ms of broken audio.
    let (aec, log) = copying();
    let out = Setup {
        aec: Some(aec),
        tts: tts(|n, input| {
            voice(input, 80, 1600, RATE)
                .map(move |event| {
                    event.map(|mut event| {
                        if let (0, TtsOutput::Audio { frame, .. }) = (n, &mut event.kind) {
                            frame.samples.fill(f32::NAN);
                        }
                        event
                    })
                })
                .boxed()
        }),
        speech: vec![(1000, 2000), (5000, 5500)],
        ..talking()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
    let report = (2890, EngineEvent::AecFailed { error: refused() });
    assert_eq!(reports(&out), [report]);
    assert_eq!(log.calls().matches("xr").count(), 20);
}

#[tokio::test(start_paused = true)]
async fn a_refusal_once_the_user_is_done_harms_no_turn() {
    // The user is done 600 ms after the last word and the transcript comes 47 ms later. The
    // device delivers the broken frame at 2625 ms, and at 6645 ms, right before the turn ends.
    let (aec, _) = copying();
    let out = Setup {
        aec: Some(aec),
        stt: stt(|_, audio| timed(drained(audio), vec![(47, Ok(heard(" ")))])),
        input: Some(|index| match index / 16 {
            1000..2000 | 5000..6000 => 0.5,
            2620..2630 | 6640..6650 => f32::NAN,
            _ => 0.0,
        }),
        ..Setup::default()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::NoSpeech; 2]);
    let report = |at| (at, EngineEvent::AecFailed { error: refused() });
    assert_eq!(reports(&out), [report(2630), report(6650)]);
}

#[tokio::test(start_paused = true)]
async fn each_run_reports_a_broken_canceller_anew() {
    // The fake refuses what is captured while nothing is played. It does so twice in a row, then
    // it cleans one frame and refuses the next.
    let periods = [(0, 1), (0, 1), (1, 2)];
    let mut engine = cleaning(copying().0);
    for _ in 0..3 {
        let events = run_by_hand(&mut engine, EngineConfig::default(), &periods).await;
        let error = backend("backend error: captured before its far end");
        assert_eq!(events, vec![EngineEvent::AecFailed { error }; 2]);
    }
}

#[test]
fn a_canceller_that_does_not_fit_the_capture_is_refused() {
    let longest = Reframer::MAX_FRAME_LEN;
    for (sample_rate, frame_len, fits) in [
        (15_999, 160, false),
        (16_000, 160, true),
        (16_001, 160, false),
        (48_000, 480, false),
        (16_000, 0, false),
        (16_000, 1, true),
        (16_000, longest, true),
        (16_000, longest + 1, false),
    ] {
        let aec = copying().0.with_frames(sample_rate, frame_len);
        let engine = FullDuplexEngine::new(
            answering_stt("hi"),
            quiet_mid(),
            speaking_tts(),
            LoudVad,
            aec,
            options(),
        );
        let refused = matches!(engine.err(), Some(Error::Unsupported(_)));
        assert_eq!(!refused, fits, "{frame_len} samples at {sample_rate} Hz");
    }
}
