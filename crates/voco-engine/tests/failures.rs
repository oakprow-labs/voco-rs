mod support;

use futures::StreamExt;
use support::*;
use voco_core::{AudioFrame, Error, Event, EventStream, MidOutput, TtsInput, TtsOutput, TurnId};
use voco_engine::{EngineStage, TurnOutcome};

fn failed(stage: EngineStage, text: &str) -> TurnOutcome {
    TurnOutcome::Failed {
        stage,
        error: backend(text),
    }
}

/// The user speaks twice; the first turn goes wrong and the second must not.
fn twice() -> Setup {
    Setup {
        speech: vec![(1000, 2000), (12_000, 13_000)],
        options: options()
            .with_mid_limit(ms(2000))
            .with_tts_limit(ms(1500))
            .with_playback_limit(ms(500)),
        ..talking()
    }
}

async fn first_fails(setup: Setup, first: TurnOutcome) -> Outcome {
    let out = setup.run(17_000).await;
    assert_eq!(out.outcomes(), [first, TurnOutcome::Completed]);
    out
}

fn mid_first(items: Vec<(u64, Result<MidOutput, Error>)>, hangs: bool) -> Setup {
    let good = replying_mid();
    Setup {
        mid: mid(move |n, input| match (n, hangs) {
            (0, true) => timed(asked(input), items.clone()).chain(hang()).boxed(),
            (0, false) => timed(asked(input), items.clone()),
            _ => voco_core::Mid::run(&*good, input, Default::default()),
        }),
        ..twice()
    }
}

fn tts_first(
    first: impl Fn(EventStream<TtsOutput>) -> EventStream<TtsOutput> + Send + Sync + 'static,
) -> Setup {
    Setup {
        tts: tts(move |n, input| match n {
            0 => first(voice(input, 80, 1600, RATE)),
            _ => voice(input, 80, 1600, RATE),
        }),
        ..twice()
    }
}

#[tokio::test(start_paused = true)]
async fn a_middle_error_ends_only_its_turn() {
    let stream_error = mid_first(vec![(20, Err(backend("x")))], false);
    first_fails(stream_error, failed(EngineStage::Mid, "x")).await;
    let reported = MidOutput::Error {
        message: "y".into(),
    };
    let reported = mid_first(vec![(20, Ok(reported))], false);
    first_fails(reported, failed(EngineStage::Mid, "y")).await;
}

#[tokio::test(start_paused = true)]
async fn a_middle_that_ends_without_done_or_asks_for_a_tool_fails() {
    let call = voco_core::ToolCall::new("1".into(), "f".into(), "{}".into());
    let calls = vec![(0, Ok(MidOutput::ToolCall(call))), (0, Ok(done()))];
    let refused = Error::Unsupported("the engine runs no tools, and f was called".into());
    let half = vec![(0, Ok(delta("Half a")))];
    for (items, error) in [
        (half, backend("it ended before its reply was done")),
        (calls, refused),
    ] {
        let stage = EngineStage::Mid;
        let failed = TurnOutcome::Failed { stage, error };
        first_fails(mid_first(items, false), failed).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_middle_that_goes_quiet_is_dropped_at_the_limit() {
    let limit = || timed_out(EngineStage::Mid, 2000);
    let out = first_fails(mid_first(vec![], true), limit()).await;
    assert_eq!(out.turns()[0].0, 4650);
    let out = first_fails(mid_first(vec![(500, Ok(delta("Well, ")))], true), limit()).await;
    assert_eq!(out.turns()[0].0, 5150);
    // Empty deltas are not progress.
    let empty = mid_first(vec![(500, Ok(delta(""))), (900, Ok(delta("")))], true);
    let out = first_fails(empty, limit()).await;
    assert_eq!(out.turns()[0].0, 4650);
    for (delay, ok) in [(1990, true), (2010, false)] {
        let items = vec![(delay, Ok(delta("Yes."))), (delay, Ok(done()))];
        let out = mid_first(items, false).run(11_000).await;
        assert_eq!(out.outcomes()[0] == TurnOutcome::Completed, ok, "{delay}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_voice_error_ends_only_its_turn() {
    let at_once = tts_first(|_| futures::stream::iter([Err(backend("x"))]).boxed());
    let out = first_fails(at_once, failed(EngineStage::Tts, "x")).await;
    assert_eq!(out.history()[..2], [("hi", false), ("hi", false)]);

    let ended = tts_first(|events| events.take(1).boxed());
    let out = ended.run(9000).await;
    assert!(matches!(
        out.outcomes()[0],
        TurnOutcome::Failed {
            stage: EngineStage::Tts,
            ..
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn only_the_heard_part_of_a_failed_reply_is_kept() {
    // The first phrase plays for 100 ms from 2885 ms; the voice fails 200 ms after it.
    let setup = tts_first(|events| {
        let broken = futures::stream::once(async {
            tokio::time::sleep(ms(200)).await;
            Err(backend("x"))
        });
        events.take(1).chain(broken).boxed()
    });
    let out = first_fails(setup, failed(EngineStage::Tts, "x")).await;
    assert_eq!(out.history()[..2], [("hi", false), ("Hello there.", true)]);
}

/// A voice that speaks `phrases` phrases of 500 ms at `rate` and fails 1.5 s after the last.
fn fails_late(phrases: usize, rate: u32) -> std::sync::Arc<FakeTts> {
    tts(move |_, input| {
        let broken = futures::stream::once(async {
            tokio::time::sleep(ms(1500)).await;
            Err(backend("x"))
        });
        voice(input, 80, rate as usize / 2, rate)
            .take(phrases)
            .chain(broken)
            .boxed()
    })
}

/// The rates of the voice and the device.
const RATES: [(u32, u32); 5] = [
    (16_000, 16_000),
    (24_000, 48_000),
    (16_000, 48_000),
    (24_000, 44_100),
    (48_000, 16_000),
];

#[tokio::test(start_paused = true)]
async fn a_phrase_that_played_out_is_kept_at_any_rate() {
    for (rate, device_rate) in RATES {
        for (phrases, heard) in [(1, "Hello there."), (2, "Hello there. Bye.")] {
            let out = Setup {
                device_rate,
                tts: fails_late(phrases, rate),
                ..talking()
            }
            .run(9000)
            .await;
            assert_eq!(out.outcomes(), [failed(EngineStage::Tts, "x")]);
            let expected = [("hi", false), (heard, true)];
            assert_eq!(out.history(), expected, "{rate} Hz on {device_rate} Hz");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_phrase_that_played_out_is_kept_when_the_middle_stalls_or_a_stop_comes() {
    let stalls = || {
        let phrases = vec![(100, Ok(delta("Hello there. "))), (50, Ok(delta("Bye.")))];
        Setup {
            mid: mid(move |_, input| timed(asked(input), phrases.clone()).chain(hang()).boxed()),
            device_rate: 48_000,
            tts: tts(|_, input| voice(input, 80, 12_000, 24_000)),
            options: options().with_mid_limit(ms(3000)),
            ..talking()
        }
    };
    let ends = [
        (4500, TurnOutcome::Stopped),
        (9000, timed_out(EngineStage::Mid, 3000)),
    ];
    for (stop, outcome) in ends {
        let out = stalls().run(stop).await;
        assert_eq!(out.outcomes(), [outcome]);
        assert_eq!(out.history(), [("hi", false), ("Hello there. Bye.", true)]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_phrase_counts_as_heard_from_its_last_sample_at_any_rate() {
    // The device takes the last of the first phrase at 3375 ms and of the second at 3875 ms, or
    // 10 ms later if the capture is resampled too and ends the user's turn a frame later.
    let kept = [
        (3370, None),
        (3380, Some("Hello there.")),
        (3870, Some("Hello there.")),
        (3880, Some("Hello there. Bye.")),
    ];
    for (rate, device_rate) in RATES {
        let late = if device_rate == RATE { 0 } else { 10 };
        for (stop, heard) in kept {
            let stop = stop + late;
            let out = Setup {
                device_rate,
                tts: fails_late(2, rate),
                ..talking()
            }
            .run(stop)
            .await;
            let reply = heard.map(|text| (text, true));
            let expected: Vec<_> = [("hi", false)].into_iter().chain(reply).collect();
            let case = format!("{rate} Hz on {device_rate} Hz at {stop} ms");
            assert_eq!(out.history(), expected, "{case}");
        }
    }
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
async fn audio_still_queued_when_a_reply_fails_is_not_played() {
    let setup = Setup {
        speech: vec![(1000, 2000)],
        tts: tts(|_, input| {
            let broken = futures::stream::once(async {
                tokio::time::sleep(ms(200)).await;
                Err(backend("x"))
            });
            let second_of_audio = voice(input, 80, 16_000, RATE).take(1);
            second_of_audio.chain(broken).boxed()
        }),
        ..twice()
    };
    let out = setup.run(9000).await;
    assert_eq!(out.outcomes(), [failed(EngineStage::Tts, "x")]);
    // Audio arrives at 2880 ms and the voice fails at 3080 ms.
    let loud = out.loud();
    assert!((190 * 16..=210 * 16).contains(&loud), "{loud} loud samples");
    assert_eq!(out.history(), [("hi", false)]);
}

#[tokio::test(start_paused = true)]
async fn what_was_heard_is_counted_from_the_start_of_each_reply() {
    // The first reply plays for 2 s; the second fails 200 ms into its first second.
    let setup = Setup {
        tts: tts(|n, input| {
            let speech = voice(input, 80, 16_000, RATE);
            if n == 0 {
                return speech;
            }
            let broken = futures::stream::once(async {
                tokio::time::sleep(ms(200)).await;
                Err(backend("x"))
            });
            speech.take(1).chain(broken).boxed()
        }),
        ..twice()
    };
    let out = setup.run(17_000).await;
    let outcomes = [TurnOutcome::Completed, failed(EngineStage::Tts, "x")];
    assert_eq!(out.outcomes(), outcomes);
    let heard = [("hi", false), ("Hello there. Bye.", false), ("hi", false)];
    assert_eq!(out.history(), heard);
}

#[tokio::test(start_paused = true)]
async fn a_voice_does_not_time_out_while_the_middle_is_slow() {
    // The first text is spoken by 3330 ms at the latest and the next one comes at 4550 ms.
    let items = vec![
        (100, Ok(delta("Hello there."))),
        (1800, Ok(delta("Bye."))),
        (0, Ok(done())),
    ];
    let setup = Setup {
        options: twice().options.with_tts_limit(ms(1000)),
        ..mid_first(items, false)
    };
    let out = setup.run(9000).await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
}

#[tokio::test(start_paused = true)]
async fn audio_for_text_that_was_never_sent_fails_the_turn() {
    let setup = tts_first(|events| {
        events
            .map(|event| {
                event.map(|event| {
                    let kind = TtsOutput::Audio {
                        frame: AudioFrame::new(vec![0.5; 160], RATE),
                        covers_text_range: 0..999,
                    };
                    Event::new(event.turn_id, event.seq, kind)
                })
            })
            .boxed()
    });
    let out = setup.run(9000).await;
    assert!(matches!(
        out.outcomes()[0],
        TurnOutcome::Failed {
            stage: EngineStage::Tts,
            ..
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_says_it_is_done_without_a_sound_fails_the_turn() {
    let silent = tts_first(|events| {
        events
            .map(|event| {
                event.map(|mut event| {
                    if let TtsOutput::Audio { frame, .. } = &mut event.kind {
                        frame.samples.clear();
                    }
                    event
                })
            })
            .boxed()
    });
    let text = "it was done without any audio";
    let out = first_fails(silent, failed(EngineStage::Tts, text)).await;
    assert_eq!(out.history()[..2], [("hi", false), ("hi", false)]);
}

#[tokio::test(start_paused = true)]
async fn a_voice_does_not_time_out_while_its_audio_waits_for_playback() {
    // Each phrase is 8 s long and playback holds 3 s.
    let setup = Setup {
        tts: tts(|_, input| voice(input, 80, 8 * RATE as usize, RATE)),
        options: options().with_tts_limit(ms(1000)),
        ..talking()
    };
    let out = setup.run(25_000).await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(out.loud(), 16 * RATE as usize);
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_takes_text_slowly_has_not_stalled() {
    // It reads a phrase every 700 ms and speaks after the last one. For the first 14 s more
    // text waits than its queue holds.
    let phrases = 30;
    let items = vec![
        (0, Ok(delta(&"One two three four five. ".repeat(phrases)))),
        (0, Ok(done())),
    ];
    let slow = |_, input: futures::stream::BoxStream<'static, Event<TtsInput>>| {
        let read = input.then(|event| async move {
            tokio::time::sleep(ms(700)).await;
            event
        });
        futures::stream::once(read.collect::<Vec<_>>())
            .flat_map(|all| voice(futures::stream::iter(all).boxed(), 0, 1600, RATE))
            .boxed()
    };
    let setup = Setup {
        tts: tts(slow),
        mid: mid(move |_, input| timed(asked(input), items.clone())),
        options: options().with_tts_limit(ms(8000)),
        ..talking()
    };
    let out = setup.run(40_000).await;
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
}

/// The reply starts at 2650 ms.
const REPLY: u64 = 2650;

#[tokio::test(start_paused = true)]
async fn a_voice_that_never_ends_is_cut_off_at_the_longest_reply() {
    let endless = tts_first(|events| {
        let numbered = futures::stream::iter(9..).then(|seq| async move {
            tokio::time::sleep(ms(50)).await;
            let kind = TtsOutput::Audio {
                frame: AudioFrame::new(vec![0.5; 1600], RATE),
                covers_text_range: 17..17,
            };
            Ok(Event::new(TurnId(0), seq, kind))
        });
        events.take(2).chain(numbered).boxed()
    });
    let setup = Setup {
        options: endless.options.clone().with_max_reply(ms(3000)),
        ..endless
    };
    let out = first_fails(setup, timed_out(EngineStage::Tts, 3000)).await;
    assert_eq!(out.turns()[0].0, REPLY + 3000);
    // From 2885 ms to the end of the first reply, and the whole second one.
    assert_eq!(out.loud(), 277 * 160 + 3200);
}

#[tokio::test(start_paused = true)]
async fn a_middle_that_never_ends_is_cut_off_at_the_longest_reply() {
    let good = replying_mid();
    let endless = mid(move |n, input| match n {
        0 => futures::stream::once(asked(input))
            .flat_map(|turn| {
                futures::stream::iter(0..).then(move |seq| async move {
                    tokio::time::sleep(ms(200)).await;
                    Ok(Event::new(turn, seq, delta("Go on. ")))
                })
            })
            .boxed(),
        _ => voco_core::Mid::run(&*good, input, Default::default()),
    });
    let setup = Setup {
        mid: endless,
        options: twice().options.with_max_reply(ms(3000)),
        ..twice()
    };
    let out = first_fails(setup, timed_out(EngineStage::Mid, 3000)).await;
    assert_eq!(out.turns()[0].0, REPLY + 3000);
}

#[tokio::test(start_paused = true)]
async fn a_reply_may_last_exactly_as_long_as_the_longest() {
    let length = twice().run(6000).await.turns()[0].0 - REPLY;
    for (limit, ok) in [(length + 10, true), (length, true), (length - 10, false)] {
        let setup = Setup {
            options: twice().options.with_max_reply(ms(limit)),
            ..twice()
        };
        let cut = timed_out(EngineStage::Playback, limit);
        let expected = if ok { TurnOutcome::Completed } else { cut };
        assert_eq!(setup.run(6000).await.outcomes(), [expected], "{limit}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_of_rate_within_a_reply_fails_the_turn() {
    for (rates, ok) in [
        ([RATE, RATE], true),
        ([RATE, 24_000], false),
        ([0, 0], false),
    ] {
        let setup = tts_first(move |events| {
            events
                .enumerate()
                .map(move |(n, event)| {
                    event.map(|mut event| {
                        if let TtsOutput::Audio { frame, .. } = &mut event.kind {
                            frame.sample_rate = rates[n];
                        }
                        event
                    })
                })
                .boxed()
        });
        let out = setup.run(9000).await;
        assert_eq!(out.outcomes()[0] == TurnOutcome::Completed, ok, "{rates:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_hangs_is_dropped_at_the_limit() {
    // The last text is sent at 2810 ms, when the middle is done.
    let out = first_fails(
        tts_first(|events| hang().inspect(move |_| _ = &events).boxed()),
        timed_out(EngineStage::Tts, 1500),
    )
    .await;
    assert_eq!(out.turns()[0].0, 4310);
    // A stage that drops its input takes no text from the first phrase on, at 2800 ms.
    let out = first_fails(tts_first(|_| hang()), timed_out(EngineStage::Tts, 1500)).await;
    assert_eq!(out.turns()[0].0, 4300);
    // The first phrase's audio came at 2880 ms and the second's never does.
    let half = tts_first(|events| events.take(1).chain(hang()).boxed());
    let out = first_fails(half, timed_out(EngineStage::Tts, 1500)).await;
    assert_eq!(out.turns()[0].0, 4380);
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_stops_reading_a_long_reply_is_dropped() {
    let words = "One two three. ".repeat(100);
    let setup = Setup {
        tts: tts_first(|_| hang()).tts,
        ..mid_first(vec![(0, Ok(delta(&words)))], true)
    };
    let out = setup.run(9000).await;
    assert_eq!(out.outcomes(), [timed_out(EngineStage::Tts, 1500)]);
}

#[tokio::test(start_paused = true)]
async fn a_speaker_that_stops_ends_the_turn_at_the_limit() {
    let out = Setup {
        device_dies: 2930,
        ..twice()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [timed_out(EngineStage::Playback, 500)]);
    let at = out.turns()[0].0;
    assert!((3420..=3440).contains(&at), "{at}");
    assert!(out.playback.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_did_not_all_play_is_not_complete() {
    // The second phrase plays from 2985 ms to 3085 ms.
    let out = Setup {
        flushed_at: Some(3030),
        ..twice()
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [timed_out(EngineStage::Playback, 500)]);
    assert_eq!(out.history(), [("hi", false), ("Hello there.", true)]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_turn_leaves_no_run_behind() {
    let (stt, tts) = (answering_stt("hi"), tts(|_, _| hang()));
    let mid = replying_mid();
    let mid_runs = mid.runs.clone();
    let setup = Setup {
        stt: stt.clone(),
        mid,
        tts: tts.clone(),
        speech: vec![(1000, 2000)],
        ..twice()
    };
    let out = setup.run(9000).await;
    assert_eq!(out.outcomes(), [timed_out(EngineStage::Tts, 1500)]);
    for runs in [&stt.runs, &mid_runs, &tts.runs] {
        assert_eq!((runs.started(), runs.live()), (1, 0));
        assert!(runs.all_cancelled());
    }
    assert!(out.playback.is_empty());
}
