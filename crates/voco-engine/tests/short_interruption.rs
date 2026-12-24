//! What interrupts the reply is the next turn also if it is over by the time that is known.
mod support;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use futures::StreamExt;
use support::interrupting::*;
use support::*;
use voco_core::{HistoryEntry, Mark, SttEvent, TextKind};
use voco_engine::{EngineEvent, EngineStage, TurnOutcome};

use TextKind::{Final, Partial};
use TurnOutcome::{Completed, Interrupted, NoSpeech};

/// Hears `runs`, one after the other, each as [`words`] does, and gives the audio of each run whose
/// audio has closed, with its number.
fn hearing(runs: Vec<(Words, Words)>) -> (Arc<FakeStt>, Receiver<(usize, Vec<f32>)>) {
    let (sender, log) = channel();
    let stt = stt(move |n, audio| {
        let (sender, mut samples) = (sender.clone(), Vec::new());
        let end = futures::stream::once(async { None });
        let audio = audio.map(Some).chain(end).filter_map(move |frame| {
            match &frame {
                Some(frame) => samples.extend_from_slice(&frame.samples),
                None => _ = sender.send((n, std::mem::take(&mut samples))),
            }
            std::future::ready(frame)
        });
        let (early, late) = runs[n].clone();
        words(audio.boxed(), early, late)
    });
    (stt, log)
}

/// Hears `text` `delay` ms after the audio has closed.
fn after(delay: u64, text: &str) -> (Words, Words) {
    (vec![], vec![(delay, Ok(heard(text)))])
}

/// Hears `text` as a partial after 50 ms, and as [`after`] says.
fn early(delay: u64, text: &str) -> (Words, Words) {
    (vec![(50, Ok(partial(text)))], after(delay, text).1)
}

/// A first turn, "hi", and `sounds` over its reply. The device plays the first phrase of the reply
/// from 2885 ms to 3085 ms. A sound takes 100 ms to confirm, so one from 3200 ms on pauses the
/// reply at 3300 ms. The silence after it takes 320 ms to confirm, and a turn is over after 600 ms
/// of silence.
fn over(sounds: &[(u64, u64)], stt: Arc<FakeStt>) -> Setup {
    Setup {
        stt,
        tts: speaking(|_, phrase| if phrase == 0 { 3200 } else { 16_000 }),
        speech: [&[(1000, 2000)], sounds].concat(),
        ..talking()
    }
}

fn agent(text: &str) -> HistoryEntry {
    HistoryEntry::agent(text)
}

const REPLY: &str = "Hello there. Bye.";

#[tokio::test(start_paused = true)]
async fn a_word_that_interrupts_is_answered_once_its_hold_is_over() {
    // The user is done at 3400 ms, and the audio of the word closes at 3720 ms.
    for (said, delay, answered) in [
        ("stop", 60, 4000),
        // A whole sentence has a hold of 200 ms, which is over by the time the word is there.
        ("Stop.", 60, 3790),
        ("stop", 270, 4000),
        ("stop", 280, 4010),
        ("stop", 290, 4020),
        ("stop", 490, 4220),
    ] {
        let known = 3720 + delay;
        let (stt, _audio) = hearing(vec![after(50, "hi"), after(delay, said)]);
        let (mid, requests) = answering(100);
        let out = Setup {
            mid,
            ..over(&[(3200, 3400)], stt.clone())
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), [Interrupted, Completed], "{said}, {delay}");
        assert_eq!(out.starts(), [1100, known]);
        let transcripts = [(known, Partial, said), (answered, Final, said)];
        assert_eq!(out.transcripts(1), transcripts, "{said}, {delay}");

        let kept = [user("hi"), cut_off("Hello there.")];
        let sent: Vec<_> = requests.try_iter().collect();
        assert_eq!(sent, [vec![text("hi")], vec![history(&kept), text(said)]]);
        let next = [user(said), agent(REPLY)];
        assert_eq!(out.history.entries(), [kept, next].concat());
        // 420 ms of the first reply and all of the second.
        assert_eq!(out.loud(), 420 * 16 + 3200 + 16_000);
        assert_eq!((stt.runs.started(), stt.runs.live()), (2, 0));

        let trace = out.turns()[1].3;
        assert_eq!(trace.mark(Mark::SpeechEnd), Some(ms(3400)));
        assert_eq!(trace.mark(Mark::EndpointDecision), Some(ms(answered)));
    }
}

#[tokio::test(start_paused = true)]
async fn what_the_user_adds_before_the_hold_is_over_is_part_of_the_turn() {
    // The hold is over at 4000 ms. What the user adds takes 100 ms to confirm.
    for pre_roll in [0, 300, 1000] {
        for (word, pause, answered) in [
            ("stop", 330, None),
            ("stop", 400, None),
            ("stop", 490, None),
            ("stop", 500, None),
            ("stop", 510, Some(4000)),
            // The hold of a whole sentence is over before the word is there.
            ("Stop.", 400, Some(3790)),
        ] {
            let from = 3400 + pause;
            let question = "what time is it";
            let runs = vec![after(50, "hi"), after(60, word), after(60, question)];
            let (stt, audio) = hearing(runs);
            let (mid, requests) = answering(100);
            let out = Setup {
                mid,
                options: options().with_pre_roll(ms(pre_roll)),
                ..over(&[(3200, 3400), (from, from + 600)], stt.clone())
            }
            .run(12_000)
            .await;
            let mut kept = vec![user("hi"), cut_off("Hello there.")];
            let mut sent = vec![vec![text("hi")]];
            // The end of the speech and its hold.
            let over_at = from + 600 + 600;
            if let Some(answered) = answered {
                // It is then a sound over the answer to the word, and its words are there early.
                assert_eq!(out.outcomes(), [Interrupted, Interrupted, Completed]);
                let transcripts = [(3780, Partial, word), (answered, Final, word)];
                assert_eq!(out.transcripts(1), transcripts);
                sent.push(vec![history(&kept), text(word)]);
                kept.push(user(word));
                assert_eq!(out.transcripts(2).last(), Some(&(over_at, Final, question)));
                sent.push(vec![history(&kept), text(question)]);
                kept.push(user(question));
            } else {
                assert_eq!(out.outcomes(), [Interrupted, Completed], "{pause}");
                let said = "stop what time is it";
                let end = over_at + 60;
                let transcripts = [
                    (3780, Partial, word),
                    (end, Partial, said),
                    (end, Final, said),
                ];
                assert_eq!(out.transcripts(1), transcripts);
                sent.push(vec![history(&kept), text(said)]);
                kept.push(user(said));
            }
            kept.push(agent(REPLY));
            assert_eq!(out.history.entries(), kept);
            assert_eq!(requests.try_iter().collect::<Vec<_>>(), sent);
            assert_eq!((stt.runs.started(), stt.runs.live()), (3, 0));

            // Either way it is heard whole, and with nothing of the word before it.
            let lengths = audio.try_iter().map(|(n, samples)| {
                let loud = samples.iter().filter(|sample| **sample > 0.1).count();
                (
                    n,
                    samples.len() as u64 / 16 >= 600 + pre_roll.min(300),
                    loud / 16,
                )
            });
            assert_eq!(lengths.last(), Some((2, true, 600)), "{pause}, {pre_roll}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_the_user_adds_while_the_word_is_on_its_way_is_part_of_the_turn() {
    // The audio of the word closes at 3720 ms.
    for (from, delay, known) in [
        // The user goes on at 3940 ms, and the word is there long after what follows it.
        (3840, 2000, 3940),
        // The hold is over at 4000 ms, but there is no turn yet that it could end.
        (3950, 450, 4050),
    ] {
        let question = "what time is it";
        let (stt, _audio) = hearing(vec![
            after(50, "hi"),
            early(delay, "stop"),
            after(60, question),
        ]);
        let out = over(&[(3200, 3400), (from, from + 600)], stt.clone())
            .run(12_000)
            .await;
        assert_eq!(out.outcomes(), [Interrupted, Completed], "{from}, {delay}");
        assert_eq!(out.starts(), [1100, known], "{from}, {delay}");
        let said = "stop what time is it";
        let end = (from + 600 + 600 + 60).max(3720 + delay);
        assert_eq!(out.transcripts(1).last(), Some(&(end, Final, said)));
        assert_eq!(out.history.entries()[2], user(said));
        assert_eq!((stt.runs.started(), stt.runs.live()), (3, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn only_the_run_that_hears_the_end_of_the_turn_tells_whether_it_is_over() {
    // The user is done at 4440 ms, which is known at 4760 ms. The hold is 200 ms with the hint.
    let hint = SttEvent::EndOfTurnHint { p: 1.0 };
    let word = |hint: Option<SttEvent>| {
        let hint = hint.map(|hint| (300, Ok(hint)));
        let late = [(0, Ok(heard("stop")))].into_iter().chain(hint).collect();
        (vec![], late)
    };
    let question = |hint: Option<SttEvent>| {
        let hint = hint.map(|hint| (300, Ok(hint))).into_iter().collect();
        (hint, after(60, "what time is it").1)
    };
    for (word, question, over_at) in [
        (word(None), question(None), 5040),
        (word(Some(hint.clone())), question(None), 5040),
        (word(None), question(Some(hint)), 4760),
    ] {
        let (stt, _audio) = hearing(vec![after(50, "hi"), word, question]);
        let out = over(&[(3200, 3400), (3840, 4440)], stt).run(9000).await;
        assert_eq!(out.outcomes(), [Interrupted, Completed]);
        let last = (over_at + 60, Final, "stop what time is it");
        assert_eq!(out.transcripts(1).last(), Some(&last));
    }
}

#[tokio::test(start_paused = true)]
async fn the_wait_for_the_word_counts_from_the_end_of_the_turn() {
    // It is known at 4220 ms that the word interrupts, though the stage is not done with it.
    let limit = 1000;
    let end = 4230 + limit;
    for (delay, last, ended, outcome) in [
        (1500, "stop", 5220, None),
        (1510, "stop", end, Some(timed_out(EngineStage::Stt, limit))),
        (600, "", 4320, Some(NoSpeech)),
    ] {
        let run = (early(0, "stop").0, after(delay, last).1);
        let (stt, _audio) = hearing(vec![after(50, "hi"), run]);
        let out = Setup {
            options: options().with_stt_limit(ms(limit)),
            ..over(&[(3200, 3400)], stt)
        }
        .run(9000)
        .await;
        assert_eq!(out.starts(), [1100, 4220]);
        let answered = outcome.is_none();
        assert_eq!(out.outcomes()[1], outcome.unwrap_or(Completed), "{delay}");
        if answered {
            let last = out.transcripts(1).last().copied();
            assert_eq!(last, Some((ended, Final, "stop")));
        } else {
            assert_eq!(out.turns()[1].0, ended);
            assert_eq!(out.history.entries().len(), 2);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_that_fails_fails_the_whole_turn() {
    let fails = |delay| {
        (
            vec![(50, Ok(partial("stop")))],
            vec![(delay, Err(backend("x")))],
        )
    };
    let question = || after(60, "what time is it");
    let failed = |text| TurnOutcome::Failed {
        stage: EngineStage::Stt,
        error: backend(text),
    };
    let not_final = "it ended its stream before its last words were final";
    for (runs, ended, outcome) in [
        // The user goes on at 3940 ms and is done at 4440 ms.
        ([fails(800), question()], 4520, failed("x")),
        ([after(60, "stop"), fails(60)], 5100, failed("x")),
        ([(fails(0).0, vec![]), question()], 5100, failed(not_final)),
    ] {
        let (stt, _audio) = hearing([vec![after(50, "hi")], runs.into()].concat());
        let out = over(&[(3200, 3400), (3840, 4440)], stt.clone())
            .run(9000)
            .await;
        assert_eq!(out.outcomes(), [Interrupted, outcome]);
        assert_eq!(out.turns()[1].0, ended);
        assert_eq!(stt.runs.live(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn lost_audio_does_not_move_the_end_of_the_turn() {
    // The device gives 2010 ms at once, too much to be heard. The first time that is before the
    // word is there, and it takes the place of 10 ms. The second time the turn has begun.
    let lost = TurnOutcome::Failed {
        stage: EngineStage::Capture,
        error: backend("32160 samples of audio were lost"),
    };
    for (at, outcome, over_at) in [(3750, Completed, Some(ms(4010))), (3950, lost, None)] {
        let (stt, _audio) = hearing(vec![after(50, "hi"), after(200, "stop")]);
        let out = Setup {
            burst: Some((at, TOO_MUCH)),
            ..over(&[(3200, 3400)], stt)
        }
        .run(9000)
        .await;
        assert_eq!(out.starts(), [1100, 3920]);
        assert_eq!(out.outcomes(), [Interrupted, outcome]);
        let trace = out.turns()[1].3;
        assert_eq!(trace.mark(Mark::EndpointDecision), over_at);
    }
}

#[tokio::test(start_paused = true)]
async fn the_longest_utterance_counts_both_parts() {
    // The user goes on at 3900 ms, after the word is known or while it is still on its way.
    for (word, known) in [(after(60, "stop"), 3780), (early(450, "stop"), 3900)] {
        let runs = vec![
            after(50, "hi"),
            word,
            after(60, "what time is it"),
            after(60, "mm-hm"),
        ];
        let (stt, _audio) = hearing(runs);
        let out = Setup {
            options: options().with_max_utterance(ms(2000)),
            ..over(&[(3200, 3400), (3800, 5500)], stt)
        }
        .run(9000)
        .await;
        assert_eq!(out.starts()[1], known);
        let last = (5260, Final, "stop what time is it");
        assert_eq!(out.transcripts(1).last(), Some(&last), "{known}");
    }
}

/// How loud the microphone is at sample `index` while someone speaks. Neighbours differ.
fn voiced(index: u64) -> f32 {
    0.2 + (index % 4096) as f32 / 8192.0
}

/// A sound that goes on for longer than it is listened to over a reply, 2.5 s from the pause on.
#[tokio::test(start_paused = true)]
async fn a_sound_that_interrupts_after_its_audio_has_closed_is_heard_to_its_end() {
    // The reply pauses at 3300 ms, the audio of the sound closes at 5800 ms, and its words are
    // there at 5860 ms or at 6250 ms. The user is done at the end of `input`.
    type Input = fn(u64) -> f32;
    let input: [(Input, u64); 3] = [
        (
            |index| match index / 16 {
                1000..2000 | 3200..5810 => voiced(index),
                _ => 0.0,
            },
            5810,
        ),
        (
            |index| match index / 16 {
                1000..2000 | 3200..6100 => voiced(index),
                _ => 0.0,
            },
            6100,
        ),
        (
            |index| match index / 16 {
                1000..2000 | 3200..7500 => voiced(index),
                _ => 0.0,
            },
            7500,
        ),
    ];
    for (input, until) in input {
        for delay in [60, 450] {
            let first = (
                vec![(100, Ok(partial("yeah")))],
                after(delay, "yeah stop").1,
            );
            let (stt, audio) = hearing(vec![after(50, "hi"), first, after(60, "not today")]);
            let out = Setup {
                input: Some(input),
                ..over(&[], stt)
            }
            .run(12_000)
            .await;
            let known = 5800 + delay;
            assert_eq!(out.starts(), [1100, known]);
            assert_eq!(out.outcomes(), [Interrupted, Completed]);
            // The hold counts from the end of the speech.
            let over_at = (until + 600).max(known + 10);
            let last = (over_at + 60, Final, "yeah stop not today");
            assert_eq!(out.transcripts(1).last(), Some(&last), "{until}, {delay}");
            // Between them, the two runs get all of it, and nothing twice.
            let runs: Vec<_> = audio
                .try_iter()
                .skip(1)
                .map(|(_, samples)| samples)
                .collect();
            let all: Vec<_> = (2900 * 16..over_at * 16).map(input).collect();
            assert_eq!(runs[0].len(), 2900 * 16);
            assert!(runs.concat() == all, "{until}, {delay}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_gap_in_a_long_sound_ends_the_turn_until_it_is_known_what_the_sound_is() {
    // The sound goes on all the time. Its audio closes at 5800 ms, and its last words are there at
    // 6250 ms. If they interrupt, the next turn needs all that was said in between.
    let sound = |last| {
        let first = (vec![(100, Ok(partial("yeah")))], after(450, last).1);
        let (stt, _audio) = hearing(vec![after(50, "hi"), first, after(60, "not today")]);
        over(&[(3200, 12_000)], stt)
    };
    let lost = |last, at| Setup {
        burst: Some((at, TOO_MUCH)),
        ..sound(last)
    };
    let refused: fn(u64) -> f32 = |index| match index / 16 {
        6000..6010 => f32::NAN,
        1000..2000 | 3200..12_000 => 0.5,
        _ => 0.0,
    };
    let refusing = |aec| Setup {
        input: Some(refused),
        aec,
        ..sound("yeah stop")
    };
    let stops = Setup {
        device_dies: 5810,
        options: options().with_capture_limit(ms(400)),
        ..sound("yeah")
    };
    // The second run has heard the rest of this one by 6700 ms, and is done at 6760 ms.
    let heard = Setup {
        speech: vec![(1000, 2000), (3200, 6100)],
        ..lost("yeah stop", 6720)
    };
    let (capture, aec) = (Some(EngineStage::Capture), FakeAec::new(|_, near| near).0);
    for (case, (setup, turns, stage)) in [
        (lost("yeah stop", 5790), 1, capture),
        (lost("yeah stop", 5800), 1, capture),
        (lost("yeah stop", 6240), 1, capture),
        (lost("yeah stop", 6250), 2, capture),
        (lost("yeah", 6240), 1, capture),
        (lost("yeah", 6250), 1, None),
        (refusing(None), 1, Some(EngineStage::Vad)),
        (refusing(Some(aec)), 1, Some(EngineStage::Aec)),
        (stops, 1, capture),
        (heard, 2, None),
    ]
    .into_iter()
    .enumerate()
    {
        let out = setup.run(9000).await;
        assert_eq!(out.starts().len(), turns, "{case}");
        let ended_by = match out.outcomes().last() {
            Some(TurnOutcome::Failed { stage, .. } | TurnOutcome::TimedOut { stage, .. }) => {
                Some(*stage)
            }
            _ => None,
        };
        assert_eq!(ended_by, stage, "{case}");
        assert_eq!(out.capture_lost().len(), usize::from(stage.is_none()));
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_sound_that_waited_for_a_transcript_is_heard_to_its_end() {
    // The transcript of the first turn comes at 6200 ms. What was said since 2700 ms is then a
    // sound over the reply. Its first 2.5 s go to the stage at once, up to 5300 ms.
    for (until, over_at) in [
        (5290, 6320),
        (5300, 6320),
        (5310, 6320),
        (6100, 6700),
        (8000, 8600),
    ] {
        let first = (
            vec![(100, Ok(partial("wait a second")))],
            after(60, "wait a second").1,
        );
        let (stt, audio) = hearing(vec![after(3600, "hi"), first, after(60, "not today")]);
        let out = over(&[(2700, until)], stt).run(14_000).await;
        assert_eq!(out.outcomes(), [Interrupted, Completed], "{until}");
        assert_eq!(out.starts(), [1100, 6310]);
        let last = (over_at + 60, Final, "wait a second not today");
        assert_eq!(out.transcripts(1).last(), Some(&last), "{until}");
        let lengths: Vec<_> = audio
            .try_iter()
            .map(|(_, samples)| samples.len() / 16)
            .collect();
        // The silence that had begun by then goes to both.
        let rest = until + 600 - until.min(5300);
        assert_eq!(lengths[1..], [2700, rest as usize]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_word_that_waited_for_a_transcript_is_answered_with_what_followed_it() {
    // The transcript of the first turn comes at 6200 ms. The two parts were said while it was on
    // its way, and the hold between them counts as it would have then.
    for (from, turns) in [(3900, 1), (3910, 2)] {
        let runs = vec![
            after(3600, "hi"),
            after(60, "stop"),
            after(60, "what time is it"),
        ];
        let (stt, _audio) = hearing(runs);
        let out = over(&[(3200, 3400), (from, 4500)], stt).run(14_000).await;
        let outcomes = [vec![Interrupted; turns], vec![Completed]].concat();
        assert_eq!(out.outcomes(), outcomes, "{from}");
        let entries = out.history.entries();
        let said: Vec<_> = entries.iter().filter(|entry| !entry.interrupted).collect();
        let words: Vec<_> = said.iter().map(|entry| entry.text.as_str()).collect();
        let parts: &[&str] = match turns {
            1 => &["stop what time is it"],
            _ => &["stop", "what time is it"],
        };
        assert_eq!(words, [&["hi"], parts, &[REPLY]].concat());
    }
}

#[tokio::test(start_paused = true)]
async fn the_word_is_shown_right_after_the_turn_it_interrupted() {
    let (stt, _audio) = hearing(vec![after(50, "hi"), after(60, "stop")]);
    let out = over(&[(3200, 3400)], stt).run(9000).await;
    let at_once: Vec<_> = out.events.iter().filter(|event| event.0 == 3780).collect();
    assert!(matches!(
        at_once[..],
        [
            (_, EngineEvent::Overlap { .. }),
            (_, EngineEvent::TurnEnded { .. }),
            (_, EngineEvent::TurnStarted { .. }),
            (_, EngineEvent::Transcript { kind: Partial, .. }),
        ]
    ));
}
