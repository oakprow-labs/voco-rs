mod support;

use std::sync::{Arc, Mutex};

use futures::{FutureExt, StreamExt};
use support::*;
use voco_core::{
    AudioFrame, EchoMid, Error, Event, LatencyRow, LoopbackAudioMid, MidInput, MidOutput,
    ScriptedMid, ScriptedStt, ScriptedTts, TextKind, TtsOutput, TurnId,
};
use voco_engine::{EngineEvent, EngineOptions, HalfDuplexEngine, TurnOutcome};

const T0: TurnId = TurnId(0);

#[tokio::test(start_paused = true)]
async fn a_full_turn_reports_each_step_and_plays_the_reply() {
    let out = talking().run(5000).await;
    let trace = Some(out.turns()[0].3);
    let ended = out.turns()[0].0;
    assert_eq!(
        out.events,
        [
            (1100, EngineEvent::TurnStarted { turn_id: T0 }),
            (
                2650,
                EngineEvent::Transcript {
                    turn_id: T0,
                    kind: TextKind::Partial,
                    text: "hi".into()
                }
            ),
            (
                2650,
                EngineEvent::Transcript {
                    turn_id: T0,
                    kind: TextKind::Final,
                    text: "hi".into()
                }
            ),
            (
                2800,
                EngineEvent::AgentText {
                    turn_id: T0,
                    text: "Hello there.".into()
                }
            ),
            (
                2810,
                EngineEvent::AgentText {
                    turn_id: T0,
                    text: " Bye.".into()
                }
            ),
            (
                ended,
                EngineEvent::TurnEnded {
                    turn_id: T0,
                    outcome: TurnOutcome::Completed,
                    trace
                }
            ),
        ]
    );
    assert_eq!(out.history(), [("hi", false), ("Hello there. Bye.", false)]);
    assert_eq!(out.loud(), 3200);
}

#[tokio::test(start_paused = true)]
async fn the_latency_trace_has_the_scripted_delays() {
    let out = talking().run(5000).await;
    let trace = &out.turns()[0].3;
    assert_eq!(row(trace, LatencyRow::Endpointing), Some(600));
    assert_eq!(row(trace, LatencyRow::SttFinal), Some(50));
    assert_eq!(row(trace, LatencyRow::MidFirstToken), Some(100));
    assert_eq!(row(trace, LatencyRow::TtsFirstAudio), Some(80));
    // The device takes the audio at 2885 ms and the engine sees it on its next tick.
    assert_eq!(row(trace, LatencyRow::Total), Some(890));
}

#[tokio::test(start_paused = true)]
async fn two_turns_get_one_run_of_each_stage() {
    let (mid, tts) = (replying_mid(), speaking_tts());
    let out = Setup {
        mid: mid.clone(),
        tts: tts.clone(),
        speech: vec![(1000, 2000), (5000, 5500)],
        ..talking()
    }
    .run(9000)
    .await;
    let ids: Vec<_> = out.turns().iter().map(|t| (t.1, t.2.clone())).collect();
    assert_eq!(
        ids,
        [(0, TurnOutcome::Completed), (1, TurnOutcome::Completed)]
    );
    let turn = [("hi", false), ("Hello there. Bye.", false)];
    assert_eq!(out.history(), [turn, turn].concat());
    for runs in [&mid.runs, &tts.runs] {
        assert_eq!((runs.started(), runs.live()), (2, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_transcript_sends_no_request() {
    for events in [vec![], vec![(10, Ok(heard(" ")))]] {
        let mid = replying_mid();
        let out = Setup {
            stt: stt(move |_, audio| timed(drained(audio), events.clone())),
            mid: mid.clone(),
            ..talking()
        }
        .run(5000)
        .await;
        assert_eq!(out.outcomes(), [TurnOutcome::NoSpeech]);
        assert_eq!(mid.runs.started(), 0);
        assert!(out.history().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_with_nothing_to_say_completes_without_a_voice() {
    for reply in [vec![], vec![(0, Ok(delta(" \n")))]] {
        let tts = speaking_tts();
        let out = Setup {
            mid: mid(move |_, input| {
                let mut items = reply.clone();
                items.push((0, Ok(done())));
                timed(asked(input), items)
            }),
            tts: tts.clone(),
            ..talking()
        }
        .run(5000)
        .await;
        assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
        assert_eq!(tts.runs.started(), 0);
        assert_eq!(out.history(), [("hi", false)]);
    }
}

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
async fn a_slow_voice_does_not_make_the_reply_choppy() {
    // The voice takes 700 ms a phrase and the text stalls after 500 ms, but only the voice stalls.
    let words = "One two three. ".repeat(20);
    let text = words.clone();
    let out = Setup {
        mid: mid(move |_, input| {
            let mut items: Vec<_> = text
                .chars()
                .map(|c| (0, Ok(delta(c.encode_utf8(&mut [0; 4])))))
                .collect();
            items.push((0, Ok(done())));
            timed(asked(input), items)
        }),
        tts: tts(|_, input| voice(input, 700, 160, RATE)),
        ..talking()
    }
    .run(20_000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    for phrase in out.phrases() {
        assert_eq!(phrase.trim(), "One two three.");
    }
    assert_eq!(out.said(), words);
}

#[tokio::test(start_paused = true)]
async fn text_that_stalls_is_spoken_without_waiting_for_the_sentence() {
    let out = Setup {
        mid: mid(|_, input| {
            let items = vec![
                (100, Ok(delta("Let me see"))),
                (900, Ok(delta(", yes."))),
                (0, Ok(done())),
            ];
            timed(asked(input), items)
        }),
        ..talking()
    }
    .run(6000)
    .await;
    assert_eq!(out.phrases(), ["Let me see", ", yes."]);
    assert!(out.events.iter().any(|(at, event)| {
        *at == 3250 && matches!(event, EngineEvent::AgentText { text, .. } if text == "Let me see")
    }));
}

#[tokio::test(start_paused = true)]
async fn audio_after_the_voice_is_done_is_not_played() {
    let out = Setup {
        tts: tts(|_, input| {
            let late = futures::stream::once(async {
                Ok(Event::new(
                    T0,
                    9,
                    TtsOutput::Audio {
                        frame: AudioFrame::new(vec![0.5; 1600], RATE),
                        covers_text_range: 17..17,
                    },
                ))
            });
            voice(input, 80, 1600, RATE).chain(late).boxed()
        }),
        ..talking()
    }
    .run(5000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.loud(), 3200);
}

#[tokio::test(start_paused = true)]
async fn events_of_another_turn_and_repeats_are_dropped() {
    let mid = mid(|_, input| {
        timed(asked(input), vec![(0, Ok(delta("Yes.")))])
            .flat_map(|event| {
                let event = event.unwrap();
                let turn = event.turn_id;
                futures::stream::iter([
                    Ok(Event::new(TurnId(77), 0, delta("stale"))),
                    Ok(event.clone()),
                    Ok(event),
                    Ok(Event::new(TurnId(77), 1, done())),
                    Ok(Event::new(turn, 1, delta(" Sure."))),
                    Ok(Event::new(turn, 2, done())),
                ])
            })
            .boxed()
    });
    let tts = tts(|_, input| {
        voice(input, 50, 160, RATE)
            .flat_map(|event| {
                let event = event.unwrap();
                let stale = Event::new(TurnId(77), event.seq, TtsOutput::Done);
                let old = Event::new(event.turn_id, event.seq, TtsOutput::Done);
                futures::stream::iter([Ok(stale), Ok(event.clone()), Ok(old), Ok(event)])
            })
            .boxed()
    });
    let out = Setup {
        mid,
        tts,
        ..talking()
    }
    .run(5000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.said(), "Yes. Sure.");
    assert_eq!(out.loud(), 320);
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_says_it_is_done_before_the_flush_is_heard_out() {
    let tts = tts(|_, input| {
        voice(input, 80, 1600, RATE)
            .flat_map(|event| {
                let event = event.unwrap();
                let (turn, seq) = (event.turn_id, 2 * event.seq);
                futures::stream::iter([
                    Ok(Event::new(turn, seq, event.kind)),
                    Ok(Event::new(turn, seq + 1, TtsOutput::Done)),
                ])
            })
            .boxed()
    });
    let out = Setup {
        mid: mid(|_, input| {
            let items = vec![(100, Ok(delta("Hello there. Bye"))), (400, Ok(done()))];
            timed(asked(input), items)
        }),
        tts: tts.clone(),
        ..talking()
    }
    .run(6000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.loud(), 3200);
    assert_eq!(tts.runs.started(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_waits_for_the_end_of_its_input_is_heard() {
    let batch = tts(|_, input| {
        let whole = input.collect::<Vec<_>>().map(futures::stream::iter);
        voice(whole.flatten_stream().boxed(), 80, 1600, RATE)
    });
    let out = Setup {
        tts: batch,
        ..talking()
    }
    .run(5000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.loud(), 3200);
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
async fn speech_is_resampled_to_the_device_and_none_is_lost() {
    let out = Setup {
        device_rate: 48_000,
        tts: tts(|_, input| voice(input, 80, 24_000, 24_000)),
        ..talking()
    }
    .run(8000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.playback.played_frames(), 96_000);
}

#[tokio::test(start_paused = true)]
async fn a_fast_voice_is_read_only_as_fast_as_it_plays() {
    let pulled = Arc::new(Mutex::new(0_usize));
    let count = Arc::clone(&pulled);
    let tts = tts(move |_, input| {
        let count = Arc::clone(&count);
        futures::stream::once(async move {
            let turn = asked(input).await;
            futures::stream::iter(0..).map(move |seq| {
                *count.lock().unwrap() += 1;
                Ok(Event::new(
                    turn,
                    seq,
                    TtsOutput::Audio {
                        frame: AudioFrame::new(vec![0.5; 1600], RATE),
                        covers_text_range: 0..0,
                    },
                ))
            })
        })
        .flatten()
        .boxed()
    });
    let out = Setup { tts, ..talking() }.run(4800).await;
    assert_eq!(out.outcomes(), [TurnOutcome::Stopped]);
    // Two seconds played, three seconds of buffer and one frame waiting for room.
    let pulled = *pulled.lock().unwrap();
    assert!((49..=52).contains(&pulled), "{pulled} frames");
}

#[tokio::test(start_paused = true)]
async fn the_core_fakes_hold_a_conversation() {
    let out = Setup {
        stt: Arc::new(ScriptedStt::new(TurnId(5), vec![heard("hello")])),
        mid: Arc::new(EchoMid::new()),
        tts: Arc::new(ScriptedTts::new()),
        speech: vec![(1000, 2000), (5000, 6000)],
        ..talking()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
    assert_eq!(out.said(), "echo: helloecho: hello");
}

#[tokio::test(start_paused = true)]
async fn the_middle_gets_the_whole_final_text_once() {
    let mid = Arc::new(ScriptedMid::new(|_| vec!["ok".into()]));
    let finals = |audio| {
        let parts = vec![(50, Ok(heard("One."))), (50, Ok(heard("Two.")))];
        timed(drained(audio), parts)
    };
    Setup {
        stt: stt(move |_, audio| finals(audio)),
        mid: mid.clone(),
        ..talking()
    }
    .run(5000)
    .await;
    assert_eq!(
        mid.requests(),
        [MidInput::UserText {
            kind: TextKind::Final,
            text: "One. Two.".into(),
            speculative: false
        }]
    );
}

#[test]
fn a_middle_or_voice_that_does_not_fit_is_refused() {
    let refused = |mid: Arc<dyn voco_core::Mid>, tts: Arc<dyn voco_core::Tts>, options| {
        HalfDuplexEngine::new(answering_stt("hi"), mid, tts, LoudVad, options)
            .err()
            .map(|e| matches!(e, Error::Unsupported(_)))
    };
    let plain = EngineOptions::default;
    assert_eq!(refused(replying_mid(), speaking_tts(), plain()), None);
    let audio_mid = Arc::new(LoopbackAudioMid::new());
    assert_eq!(refused(audio_mid, speaking_tts(), plain()), Some(true));
    let mute = tts_with(Default::default(), |_, _| hang());
    assert_eq!(refused(replying_mid(), mute, plain()), Some(true));
    for bad in [
        plain().with_mid_limit(ms(0)),
        plain().with_tts_limit(ms(0)),
        plain().with_playback_limit(ms(0)),
        plain().with_max_reply(ms(0)),
    ] {
        assert_eq!(refused(replying_mid(), speaking_tts(), bad), Some(true));
    }
}

#[tokio::test(start_paused = true)]
async fn a_stream_of_small_deltas_stays_whole() {
    let words: String = "One two three. ".repeat(40);
    let text = words.clone();
    let out = Setup {
        mid: mid(move |_, input| {
            let mut items: Vec<_> = text
                .chars()
                .map(|c| (0, Ok(MidOutput::TextDelta { text: c.into() })))
                .collect();
            items.push((0, Ok(done())));
            timed(asked(input), items)
        }),
        tts: tts(|_, input| voice(input, 30, 480, RATE)),
        ..talking()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.said(), words);
    assert_eq!(out.loud(), 40 * 480);
}
