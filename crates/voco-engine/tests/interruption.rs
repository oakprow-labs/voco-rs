//! Words over the agent's reply end it and are the next turn, without being said again.
mod support;

use std::cmp::Ordering;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use futures::{StreamExt, stream};
use support::interrupting::*;
use support::*;
use tokio::time::{Instant, sleep};
use voco_core::{
    HistoryEntry, LatencyRow, Mark, OverlapClass, OverlapConfig, SttEvent, TextKind, TurnId,
    TurnTrace,
};
use voco_engine::{EngineEvent, EngineOptions, EngineStage, TurnOutcome};

use TurnOutcome::{Completed, Interrupted, NoSpeech};

/// What the user says in one run of the speech-to-text stage: partials, each so many milliseconds
/// after the one before, and the final, 50 ms after the audio has closed.
type Said = (&'static [(u64, &'static str)], &'static str);

const HI: Said = (&[], "hi");
/// The words come 200 ms after the reply has paused.
const WAIT: Said = (&[(200, "wait a second")], "Wait a second.");

/// Hears what `runs` say, and gives the audio of each run that got to its end.
fn hearing(runs: &'static [Said]) -> (Arc<FakeStt>, Receiver<Vec<f32>>) {
    let (sender, audio) = channel();
    let stt = stt(move |n, audio| {
        let (partials, last) = runs[n];
        let sender = sender.clone();
        let read = async move {
            let frames: Vec<_> = audio.map(|frame| frame.samples).collect().await;
            _ = sender.send(frames.concat());
            TurnId(0)
        };
        let partials = partials.iter().map(|&(delay, text)| (delay, partial(text)));
        let partials = partials.map(|(delay, event)| (delay, Ok(event))).collect();
        let last = timed(read, vec![(50, Ok(heard(last)))]).map(|event| {
            event.map(|mut event| {
                event.seq += 100;
                event
            })
        });
        timed(async { TurnId(0) }, partials).chain(last).boxed()
    });
    (stt, audio)
}

/// Never stops talking in its first reply. The others are "Hello there. Bye.".
fn talkative() -> Arc<FakeMid> {
    let good = replying_mid();
    mid(move |n, input| {
        if n > 0 {
            return voco_core::Mid::run(&*good, input, Default::default());
        }
        let words = stream::iter(0..).then(|seq| async move {
            sleep(ms(20)).await;
            Ok(voco_core::Event::new(TurnId(0), seq, delta("word ")))
        });
        words.boxed()
    })
}

/// Where in the output the samples of run number `run` of the voice are.
fn spoken(out: &Outcome, run: usize) -> Vec<usize> {
    let loud = |&at: &usize| (out.played[at] - loudness(run)).abs() < 0.01;
    (0..out.played.len()).filter(loud).collect()
}

/// A reply whose first phrase the device plays from 2885 ms to 3085 ms, and whose second, of a
/// second, is paused at 3300 ms for a sound that began at 3200 ms.
fn over(until: u64, stt: Arc<FakeStt>) -> Setup {
    Setup {
        stt,
        tts: speaking(|_, phrase| if phrase == 0 { 3200 } else { 16_000 }),
        speech: vec![(1000, 2000), (3200, until)],
        ..talking()
    }
}

/// The microphone at sample `index`, loud from 1000 to 2000 ms and from 3200 to 4500 ms.
fn microphone(index: u64) -> f32 {
    match index / 16 {
        1000..2000 | 3200..4500 => 0.2 + (index % 4096) as f32 / 8192.0,
        _ => 0.0,
    }
}

#[tokio::test(start_paused = true)]
async fn the_words_that_interrupt_are_answered_together_with_what_follows() {
    let (stt, audio) = hearing(&[
        HI,
        (
            &[
                (150, "wait"),
                (50, "wait a second"),
                (400, "wait a second what"),
            ],
            "Wait a second, what about Monday?",
        ),
    ]);
    let (mid, requests) = answering(100);
    let out = Setup {
        mid,
        input: Some(microphone),
        ..over(0, stt.clone())
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    let turns = out.turns();
    assert_eq!((turns[0].0, turns[0].1, turns[1].1), (3500, 0, 1));

    // The old turn is over before the new one begins, and the words so far come with it.
    let is_overlap = |(_, event): &_| matches!(event, EngineEvent::Overlap { .. });
    let from = out.events.iter().position(is_overlap).unwrap();
    assert!(matches!(
        out.events[from + 1],
        (3500, EngineEvent::TurnEnded { .. })
    ));
    let turn_id = TurnId(1);
    let transcript = |kind, text: &str| EngineEvent::Transcript {
        turn_id,
        kind,
        text: text.into(),
    };
    let said = "Wait a second, what about Monday?";
    assert_eq!(
        out.events[from + 2..from + 7],
        [
            (3500, EngineEvent::TurnStarted { turn_id }),
            (3500, transcript(TextKind::Partial, "wait a second")),
            (3900, transcript(TextKind::Partial, "wait a second what")),
            // The user is done at 4500 ms, and the hold is 600 ms.
            (5150, transcript(TextKind::Partial, said)),
            (5150, transcript(TextKind::Final, said)),
        ]
    );

    let kept = [user("hi"), cut_off("Hello there.")];
    let sent: Vec<_> = requests.try_iter().collect();
    assert_eq!(sent, [vec![text("hi")], vec![history(&kept), text(said)]]);
    let later = [user(said), HistoryEntry::agent("Hello there. Bye.")];
    assert_eq!(out.history.entries(), [kept, later].concat());

    // One run of the stage has heard all of it, from 300 ms before the sound on.
    assert_eq!((stt.runs.started(), stt.runs.live()), (2, 0));
    let whole: Vec<_> = (2900 * 16..5100 * 16).map(microphone).collect();
    assert!(audio.try_iter().nth(1) == Some(whole));
}

/// Gives "One is here. Two is there. Three is far." in its first reply and `then` the others.
fn three_phrases(then: Arc<FakeMid>) -> Arc<FakeMid> {
    mid(move |n, input| {
        if n > 0 {
            return voco_core::Mid::run(&*then, input, Default::default());
        }
        let reply = [
            (100, delta("One is here. ")),
            (50, delta("Two is there. ")),
            (10, delta("Three is far. ")),
            (10, done()),
        ];
        let reply = reply.map(|(delay, output)| (delay, Ok(output)));
        timed(asked(input), reply.into())
    })
}

#[tokio::test(start_paused = true)]
async fn the_history_ends_with_the_last_chunk_that_was_heard_to_its_end() {
    // 420 ms of the voice have played when the reply pauses.
    let played = 420 * 16;
    for (phrase, before) in [(0, 0), (1, 3200)] {
        // The reply is interrupted one sample after the end of the phrase, at its last sample and
        // one before it.
        for (played_of_it, whole) in [(1, true), (0, true), (-1, false)] {
            let length = (played - before - played_of_it) as usize;
            let (stt, _audio) = hearing(&[HI, WAIT]);
            let (then, requests) = answering(100);
            let out = Setup {
                mid: three_phrases(then),
                tts: speaking(move |_, n| match n.cmp(&phrase) {
                    Ordering::Less => before as usize,
                    Ordering::Equal => length,
                    Ordering::Greater => 16_000,
                }),
                ..over(4500, stt)
            }
            .run(9000)
            .await;
            assert_eq!(spoken(&out, 0).len(), played as usize);
            let heard = ["", "One is here.", "One is here. Two is there."];
            let mut kept = vec![user("hi")];
            let heard = heard[phrase + usize::from(whole)];
            kept.extend((!heard.is_empty()).then(|| cut_off(heard)));
            let next = vec![history(&kept), text("Wait a second.")];
            assert_eq!(requests.try_recv(), Ok(next), "{phrase}, {length}");
            assert_eq!(out.history.entries()[..kept.len()], *kept);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_of_the_reply_is_heard_after_an_interruption() {
    // The voice has spoken more than the engine's queue for playback holds, 3 s.
    let (stt, _audio) = hearing(&[HI, WAIT]);
    let out = Setup {
        tts: speaking(|run, _| if run == 0 { 80_000 } else { 16_000 }),
        ..over(4500, stt)
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    let (first, second) = (spoken(&out, 0), spoken(&out, 1));
    assert_eq!((first.len(), second.len()), (420 * 16, 32_000));
    assert_eq!(out.loud(), first.len() + second.len());
    assert!(first.last() < second.first());
    assert!(!out.playback.is_paused());
}

#[tokio::test(start_paused = true)]
async fn the_reply_is_silent_within_150_ms_of_the_user_starting_to_speak() {
    // The detector here scores the first sample of every 10 ms.
    for from in 3200..=3210 {
        let (stt, _audio) = hearing(&[HI, WAIT]);
        let out = Setup {
            options: EngineOptions::default(),
            speech: vec![(1000, 2000), (from, 4500)],
            ..over(0, stt)
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), [Interrupted, Completed]);
        let silent = spoken(&out, 0).last().unwrap() / 16;
        let after = silent - from as usize;
        assert!((90..=150).contains(&after), "{after} ms from {from}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_stages_are_cancelled_within_100_ms_of_the_interruption() {
    let (stt, _audio) = hearing(&[HI, WAIT]);
    let setup = over(4500, stt);
    let mid = talkative();
    let voice = speaking(|_, _| 16_000);
    let start = Instant::now();
    let runs = [mid.runs.clone(), voice.runs.clone()];
    let let_go = tokio::spawn(async move {
        let gone = |runs: &Runs| runs.started() > 0 && runs.live() == 0 && runs.all_cancelled();
        while !runs.iter().all(gone) && start.elapsed() < ms(5000) {
            sleep(ms(1)).await;
        }
        start.elapsed()
    });
    let out = Setup {
        mid,
        tts: voice,
        ..setup
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    // The words come at 3500 ms.
    let at = let_go.await.unwrap();
    assert!((ms(3500)..=ms(3600)).contains(&at), "{at:?}");
}

#[tokio::test(start_paused = true)]
async fn an_interruption_before_the_reply_is_heard_leaves_two_questions() {
    // The reply would begin at 4730 ms.
    let (stt, _audio) = hearing(&[HI, WAIT]);
    let (mid, requests) = answering(2000);
    let out = Setup {
        mid,
        speech: vec![(1000, 2000), (2800, 4000)],
        ..over(0, stt)
    }
    .run(12_000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    assert_eq!(out.starts(), [1100, 3100]);
    let sent: Vec<_> = requests.try_iter().collect();
    let next = [history(&[user("hi")]), text("Wait a second.")];
    assert_eq!(sent[1], next);
    let entries = [
        user("hi"),
        user("Wait a second."),
        HistoryEntry::agent("Hello there. Bye."),
    ];
    assert_eq!(out.history.entries(), entries);
    // Only the second reply got as far as the voice.
    assert_eq!(out.loud(), 3200 + 16_000);
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_for_a_transcript_and_goes_on_is_the_next_turn() {
    // The transcript of the first turn comes at 6200 ms. What was said since 5000 ms is then a
    // sound over the reply, which pauses at 6210 ms.
    let (later, audio) = hearing(&[WAIT]);
    let stt = stt(move |n, audio| match n {
        0 => timed(drained(audio), vec![(3600, Ok(heard("hi")))]),
        _ => voco_core::Stt::run(&*later, audio, Default::default()),
    });
    let out = Setup {
        speech: vec![(1000, 2000), (5000, 7000)],
        ..over(0, stt)
    }
    .run(12_000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    assert_eq!(out.starts(), [1100, 6410]);
    assert_eq!(out.history.entries()[1], user("Wait a second."));
    let lengths: Vec<_> = audio.try_iter().map(|samples| samples.len() / 16).collect();
    assert_eq!(lengths, [7600 - 4700]);
}

#[tokio::test(start_paused = true)]
async fn the_new_turn_is_timed_on_its_own() {
    // The user is done at 3600 ms and the words come at 3850 ms, before the detector has told the
    // end of the speech. The middle goes on talking until then.
    let (stt, _audio) = hearing(&[HI, (&[(550, "wait a second")], "Wait a second.")]);
    let out = Setup {
        mid: talkative(),
        ..over(3600, stt)
    }
    .run(9000)
    .await;
    assert_eq!(out.starts(), [1100, 3850]);
    let turns = out.turns();
    assert_eq!(turns.len(), 2);
    for (_, turn, _, trace) in &turns {
        assert_eq!(trace.turn_id().0, *turn);
    }
    let trace = turns[1].3;
    assert_eq!(trace.mark(Mark::SpeechEnd), Some(ms(3600)));
    assert_eq!(trace.mark(Mark::EndpointDecision), Some(ms(4200)));
    // The reply is heard from 4485 ms on, which is noticed at the next look.
    assert_eq!(row(&trace, LatencyRow::Total), Some(890));
}

/// When the user stopped speaking and when their turn was over, for each turn with both marks.
fn ends(out: &Outcome) -> Vec<(u64, u64)> {
    let ends = |trace: TurnTrace| {
        let at = |mark| trace.mark(mark).map(|at| at.as_millis() as u64);
        Some((at(Mark::SpeechEnd)?, at(Mark::EndpointDecision)?))
    };
    out.turns()
        .into_iter()
        .filter_map(|(.., trace)| ends(trace))
        .collect()
}

/// Hears nothing in the first utterance, `delay` ms after its audio has closed, and "hi" in the
/// others.
fn slow_at_first(delay: u64) -> Arc<FakeStt> {
    stt(move |n, audio| {
        let (delay, text) = if n == 0 { (delay, "") } else { (50, "hi") };
        timed(drained(audio), vec![(delay, Ok(heard(text)))])
    })
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_ended_when_the_user_stopped_speaking() {
    // The first turn is over at 2100 ms, and its transcript is there at 4100 ms. What the user has
    // said meanwhile is listened to at 4110 ms. A turn is over after 600 ms of silence.
    for (until, over_at) in [
        (2900, 4110),
        (3490, 4110),
        (3500, 4110),
        (3510, 4110),
        (3520, 4120),
        (4110, 4710),
        (4120, 4720),
        (5000, 5600),
    ] {
        let out = Setup {
            speech: vec![(1000, 1500), (2600, until)],
            ..over(0, slow_at_first(2000))
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), [NoSpeech, Completed]);
        assert_eq!(ends(&out), [(1500, 2100), (until, over_at)], "{until}");
        let trace = out.turns()[1].3;
        let reply = trace.mark(Mark::FirstSpeakerSample).unwrap();
        assert_eq!(trace.row(LatencyRow::Total), Some(reply - ms(until)));
    }
}

#[tokio::test(start_paused = true)]
async fn each_of_several_turns_that_waited_has_its_own_end_of_speech() {
    // Every transcript takes 2 s, and the user says something every second.
    let stt = stt(|_, audio| timed(drained(audio), vec![(2000, Ok(heard("")))]));
    let out = Setup {
        speech: vec![(1000, 1500), (2600, 2900), (3600, 3900), (4600, 4900)],
        ..over(0, stt)
    }
    .run(12_000)
    .await;
    let expected = [(1500, 2100), (2900, 4110), (3900, 6120), (4900, 8130)];
    assert_eq!(ends(&out), expected);
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_ends_where_the_longest_utterance_cuts_it_off() {
    // The limit ends the first turn too, at 2000 ms.
    let out = Setup {
        options: options().with_max_utterance(ms(1000)),
        speech: vec![(1000, 1500), (2600, 9000)],
        ..over(0, slow_at_first(2000))
    }
    .run(5000)
    .await;
    assert_eq!(ends(&out), [(1500, 2000), (3600, 4010)]);
}

#[tokio::test(start_paused = true)]
async fn an_interruption_that_waited_ended_when_the_user_stopped_speaking() {
    // The transcript of the first turn comes at 4600 ms, and the reply pauses at 4610 ms. The words
    // interrupt 50 ms later, and all that still waits is listened to at 4670 ms.
    for (until, over_at) in [(3400, 4670), (4060, 4670), (4070, 4670), (4080, 4680)] {
        let stt = stt(move |n, audio| match n {
            0 => timed(drained(audio), vec![(2000, Ok(heard("hi")))]),
            _ => {
                let early = vec![(50, Ok(partial("wait a second")))];
                words(audio, early, vec![(50, Ok(heard("wait a second")))])
            }
        });
        let out = Setup {
            speech: vec![(1000, 2000), (3200, until)],
            ..over(0, stt)
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), [Interrupted, Completed]);
        assert_eq!(ends(&out), [(2000, 2600), (until, over_at)], "{until}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_to_an_interruption_can_be_interrupted() {
    let (stt, _audio) = hearing(&[HI, WAIT, WAIT, WAIT]);
    let (mid, requests) = answering(100);
    let out = Setup {
        mid,
        // Each sound begins 315 ms after the reply before it.
        speech: vec![(1000, 2000), (3200, 4200), (5400, 6400), (7600, 8600)],
        ..over(0, stt.clone())
    }
    .run(13_000)
    .await;
    assert_eq!(out.starts(), [1100, 3500, 5700, 7900]);
    let outcomes = [Interrupted, Interrupted, Interrupted, Completed];
    assert_eq!(out.outcomes(), outcomes);
    let ids: Vec<_> = out.turns().iter().map(|turn| turn.1).collect();
    assert_eq!(ids, [0, 1, 2, 3]);
    let mut kept = vec![user("hi")];
    for said in requests.try_iter().skip(1) {
        kept.push(cut_off("Hello there."));
        assert_eq!(said, [history(&kept), text("Wait a second.")]);
        kept.push(user("Wait a second."));
    }
    assert_eq!(kept.len(), 7);
    assert_eq!((stt.runs.started(), stt.runs.live()), (4, 0));
}

#[tokio::test(start_paused = true)]
async fn the_next_sound_gets_none_of_the_audio_of_the_interruption() {
    // The turn ends at 4200 ms. The next sound begins right after it and gets the audio since.
    let (stt, audio) = hearing(&[
        HI,
        (&[(550, "wait a second")], "Wait a second."),
        (&[], "mm-hm"),
    ]);
    let out = Setup {
        options: options().with_pre_roll(ms(1000)),
        speech: vec![(1000, 2000), (3200, 3600), (4250, 4400)],
        ..over(0, stt)
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    let lengths: Vec<_> = audio.try_iter().map(|samples| samples.len() / 16).collect();
    // The last one with the 320 ms of silence that ended the sound.
    assert_eq!(lengths[2], 4720 - 4200);
}

#[tokio::test(start_paused = true)]
async fn a_sound_may_interrupt_before_there_are_any_words() {
    let (stt, _audio) = hearing(&[HI, WAIT]);
    let out = Setup {
        options: options().with_overlap(OverlapConfig::default().with_min_words(0)),
        ..over(4500, stt)
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    assert_eq!(out.starts(), [1100, 3300]);
    // There is no transcript without words.
    let first = (3500, TextKind::Partial, "wait a second");
    assert_eq!(out.transcripts(1)[0], first);
    assert_eq!(out.history.entries()[1], cut_off("Hello there."));
}

#[tokio::test(start_paused = true)]
async fn words_taken_back_after_an_interruption_leave_nothing_to_answer() {
    let (stt, _audio) = hearing(&[HI, (&[(200, "wait a second")], ""), HI]);
    let out = Setup {
        speech: vec![(1000, 2000), (3200, 4500), (6000, 7000)],
        ..over(0, stt)
    }
    .run(12_000)
    .await;
    assert_eq!(out.outcomes(), [Interrupted, NoSpeech, Completed]);
    let entries = out.history.entries();
    assert_eq!(entries[..2], [user("hi"), cut_off("Hello there.")]);
    assert_eq!(entries[2], user("hi"));
}

#[tokio::test(start_paused = true)]
async fn a_stage_that_fails_after_an_interruption_ends_the_new_turn() {
    let good = hearing(&[HI, HI, HI]).0;
    let stt = stt(move |n, audio| {
        if n != 1 {
            return voco_core::Stt::run(&*good, audio, Default::default());
        }
        let words = vec![
            (200, Ok(partial("wait a second"))),
            (100, Err(backend("x"))),
        ];
        timed(async { TurnId(0) }, words)
    });
    let out = Setup {
        speech: vec![(1000, 2000), (3200, 4500), (6000, 7000)],
        ..over(0, stt)
    }
    .run(12_000)
    .await;
    let failed = TurnOutcome::Failed {
        stage: EngineStage::Stt,
        error: backend("x"),
    };
    assert_eq!(out.outcomes(), [Interrupted, failed, Completed]);
    let ends: Vec<_> = out.turns().iter().map(|turn| (turn.0, turn.1)).collect();
    assert_eq!(ends[..2], [(3500, 0), (3600, 1)]);
}

#[tokio::test(start_paused = true)]
async fn a_stage_that_ended_its_run_early_is_answered_with_what_it_heard() {
    let stt = stt(|n, audio| match n {
        0 => timed(drained(audio), vec![(50, Ok(heard("hi")))]),
        _ => timed(async { TurnId(0) }, vec![(200, Ok(heard("wait a second")))]),
    });
    let out = over(4500, stt).run(9000).await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    let transcripts = [
        (3500, TextKind::Partial, "wait a second"),
        (5100, TextKind::Final, "wait a second"),
    ];
    assert_eq!(out.transcripts(1), transcripts);
}

#[tokio::test(start_paused = true)]
async fn words_from_a_run_that_ended_before_they_interrupt_are_answered() {
    // The run ends at 3350 ms. Two words interrupt once they have lasted 500 ms after the pause.
    let stt = stt(|n, audio| match n {
        0 => timed(drained(audio), vec![(50, Ok(heard("hi")))]),
        _ => timed(async { TurnId(0) }, vec![(50, Ok(heard("stop it")))]),
    });
    let out = over(4500, stt).run(9000).await;
    assert_eq!(out.outcomes(), [Interrupted, Completed]);
    let transcripts = [
        (3800, TextKind::Partial, "stop it"),
        (5100, TextKind::Final, "stop it"),
    ];
    assert_eq!(out.transcripts(1), transcripts);
}

#[tokio::test(start_paused = true)]
async fn a_hint_from_before_the_interruption_counts_for_the_new_turn() {
    // The hint comes at 3400 ms and the words at 3500 ms. The user is done at 4500 ms, which is
    // believed after 320 ms or 3 s.
    for (p, last) in [(0.9, 4870), (0.1, 7550)] {
        let good = hearing(&[HI, (&[], "Wait a second.")]).0;
        let stt = stt(move |n, audio| {
            let last = voco_core::Stt::run(&*good, audio, Default::default());
            if n != 1 {
                return last;
            }
            let early = vec![
                (100, Ok(SttEvent::EndOfTurnHint { p })),
                (100, Ok(partial("wait a second"))),
            ];
            timed(async { TurnId(0) }, early).chain(last).boxed()
        });
        let out = over(4500, stt).run(12_000).await;
        assert_eq!(out.outcomes(), [Interrupted, Completed]);
        let transcripts = [
            (3500, TextKind::Partial, "wait a second"),
            (last, TextKind::Partial, "Wait a second."),
            (last, TextKind::Final, "Wait a second."),
        ];
        assert_eq!(out.transcripts(1), transcripts, "{p}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_longest_utterance_counts_from_the_beginning_of_the_sound() {
    let (stt, _audio) = hearing(&[HI, WAIT, HI]);
    let out = Setup {
        options: options().with_max_utterance(ms(2000)),
        ..over(9000, stt)
    }
    .run(6000)
    .await;
    let last = out.transcripts(1).last().map(|transcript| transcript.0);
    assert_eq!(last, Some(3200 + 2000 + 50));
}

/// What was reported of each sound over a reply: when, what it is, how many of each
/// class there have been, and for how many ms the reply went on.
fn reports(out: &Outcome) -> Vec<(u64, OverlapClass, [u64; 3], u128)> {
    let report = |(at, event): &(u64, EngineEvent)| match event {
        EngineEvent::Overlap {
            class,
            counts,
            silent_after,
            ..
        } => {
            let counts = [counts.noise, counts.backchannel, counts.interruption];
            Some((*at, *class, counts, silent_after.as_millis()))
        }
        _ => None,
    };
    out.events.iter().filter_map(report).collect()
}

#[tokio::test(start_paused = true)]
async fn each_sound_is_reported_with_the_counts_so_far() {
    let (stt, _audio) = hearing(&[HI, (&[], ""), (&[], "mm-hm"), WAIT]);
    let out = Setup {
        tts: speaking(|_, _| 32_000),
        speech: vec![(1000, 2000), (3200, 3300), (4000, 4100), (4700, 6000)],
        ..over(0, stt)
    }
    .run(9000)
    .await;
    assert_eq!(
        reports(&out),
        [
            (3670, OverlapClass::Noise, [1, 0, 0], 100),
            (4470, OverlapClass::Backchannel, [1, 1, 0], 100),
            (5000, OverlapClass::Interruption, [1, 1, 1], 100),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn each_sound_is_reported_with_the_time_until_the_reply_was_silent() {
    // The device takes the first of the reply at 2885 ms, which is noticed at 2890 ms.
    for (from, burst, silent_after) in [
        (2700, None, 0),
        (2780, None, 0),
        (2790, None, 0),
        (2800, None, 10),
        (2890, None, 100),
        (3200, None, 100),
        // The engine gets 300 ms of audio at once, and the reply has gone on for as long.
        (3200, Some((3205, 300)), 300),
    ] {
        let (stt, _audio) = hearing(&[HI, WAIT]);
        let out = Setup {
            speech: vec![(1000, 2000), (from, 5000)],
            burst,
            ..over(0, stt)
        }
        .run(9000)
        .await;
        let reported = reports(&out)[0].3;
        assert_eq!(reported, silent_after, "{from}, {burst:?}");
        // As far as the queue is concerned, it is what the device has played since.
        let since = spoken(&out, 0)
            .iter()
            .filter(|at| **at >= from as usize * 16)
            .count();
        assert!((since as u128 / 16).abs_diff(silent_after) <= 10, "{from}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_does_not_count_as_time_until_the_reply_was_silent() {
    // The audio of the first sound closes at 3720 ms. The second begins at 3730 ms and pauses the
    // reply at 3830 ms: after it has gone on, or while it still stands still for the first.
    for (delay, silent_after) in [(50, 60), (100, 10), (110, 0), (200, 0)] {
        let good = hearing(&[HI, WAIT]).0;
        let stt = stt(move |n, audio| match n {
            1 => timed(drained(audio), vec![(delay, Ok(heard("mm-hm")))]),
            _ => voco_core::Stt::run(&*good, audio, Default::default()),
        });
        let out = Setup {
            speech: vec![(1000, 2000), (3200, 3400), (3730, 5000)],
            ..over(0, stt)
        }
        .run(9000)
        .await;
        let reported: Vec<_> = reports(&out).iter().map(|report| report.3).collect();
        assert_eq!(reported, [100, silent_after], "{delay}");
    }
    // The first pause is over at 3170 ms, and the reply is heard from 4785 ms on, which is noticed
    // at 4790 ms.
    let out = Setup {
        mid: answering(2000).0,
        speech: vec![(1000, 2000), (2700, 2800), (4700, 6000)],
        ..over(0, hearing(&[HI, (&[], "mm-hm"), WAIT]).0)
    }
    .run(9000)
    .await;
    let reported: Vec<_> = reports(&out).iter().map(|report| report.3).collect();
    assert_eq!(reported, [0, 10]);
}

/// As [`over`], but the middle gives the second sentence `gap` ms after the first, which is spoken
/// once nothing has followed it for 500 ms. The device takes it from 3335 ms to 3525 ms, and it is
/// noticed at 3530 ms that nothing is left.
fn halting(gap: u64, sounds: &[(u64, u64)], stt: Arc<FakeStt>) -> Setup {
    let mid = mid(move |_, input| {
        let reply = [
            (100, delta("Hello there. ")),
            (gap, delta("Bye.")),
            (0, done()),
        ];
        let reply = reply.map(|(delay, event)| (delay, Ok(event)));
        timed(asked(input), reply.into())
    });
    Setup {
        mid,
        speech: [&[(1000, 2000)], sounds].concat(),
        ..over(0, stt)
    }
}

/// How long the reply went on after each sound over it had begun.
fn silent_after(out: &Outcome) -> Vec<u128> {
    reports(out).iter().map(|report| report.3).collect()
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_has_run_out_of_audio_is_silent() {
    for (from, expected) in [
        (3420, 100),
        (3430, 100),
        (3440, 90),
        (3520, 10),
        (3530, 0),
        (3540, 0),
        (3900, 0),
    ] {
        let (stt, _audio) = hearing(&[HI, (&[], "")]);
        let out = halting(3000, &[(from, from + 100)], stt).run(5000).await;
        assert_eq!(silent_after(&out), [expected], "{from}");
        let after = |at: &&usize| **at >= from as usize * 16;
        let heard = spoken(&out, 0).iter().filter(after).count() as u128 / 16;
        assert!(expected >= 100 || heard.abs_diff(expected) <= 10, "{from}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_gap_in_the_reply_does_not_count_as_time_until_it_was_silent() {
    // The sound begins at 3490 ms and pauses the reply at 3590 ms. With a gap of 700 ms, the voice
    // has more audio at 3530 ms, which is in time for the device.
    for (gap, expected) in [
        (690, 100),
        (700, 100),
        (710, 80),
        (740, 50),
        (750, 40),
        (760, 40),
    ] {
        let (stt, _audio) = hearing(&[HI, WAIT]);
        let out = halting(gap, &[(3490, 5500)], stt).run(9000).await;
        assert_eq!(silent_after(&out), [expected], "{gap}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_runs_out_after_a_pause_is_silent_too() {
    // The first sound pauses the reply from 3440 ms to 3810 ms. The other 90 ms of the sentence
    // have then played at 3900 ms.
    for (from, expected) in [(3890, 10), (3900, 0), (3910, 0)] {
        let (stt, _audio) = hearing(&[HI, (&[], ""), WAIT]);
        let out = halting(3000, &[(3340, 3440), (from, 6000)], stt)
            .run(9000)
            .await;
        assert_eq!(silent_after(&out), [100, expected], "{from}");
    }
}
