//! What the middle is told about the turns before the one it answers.
mod support;

use std::sync::Arc;

use futures::StreamExt;
use support::*;
use tokio::time::sleep;
use voco_audio::{AudioEngine, DeviceConfig, EngineConfig, FakeDevice};
use voco_core::{CancelToken, Event, History, HistoryEntry, MidInput, ScriptedMid, TextKind};
use voco_engine::{EngineStage, HalfDuplexEngine, TurnOutcome};

const WORDS: [&str; 3] = ["one", "two", "three"];

/// Hears "one" in its first run, "two" in the second and "three" in the third.
fn counting_stt() -> Arc<FakeStt> {
    stt(|n, audio| timed(drained(audio), vec![(50, Ok(heard(WORDS[n])))]))
}

fn text(text: &str) -> MidInput {
    MidInput::UserText {
        kind: TextKind::Final,
        text: text.into(),
        speculative: false,
    }
}

fn history(entries: &[HistoryEntry]) -> MidInput {
    let mut history = History::new();
    entries
        .iter()
        .cloned()
        .for_each(|entry| history.push(entry));
    MidInput::History(history)
}

fn user(text: &str) -> HistoryEntry {
    HistoryEntry::user(text)
}

/// Answers "one" with "Got one." and so on, and records what it is asked.
fn answering_mid() -> Arc<ScriptedMid> {
    Arc::new(ScriptedMid::new(|text| vec![format!("Got {text}.")]))
}

/// The user speaks three times, with room for a whole turn and its limits in between.
fn thrice(mid: Arc<ScriptedMid>) -> Setup {
    Setup {
        stt: counting_stt(),
        mid,
        speech: vec![(1000, 2000), (12_000, 13_000), (24_000, 25_000)],
        options: options().with_tts_limit(ms(1500)),
        ..Setup::default()
    }
}

#[tokio::test(start_paused = true)]
async fn each_request_carries_the_turns_before_it_and_not_its_own_question() {
    let mid = answering_mid();
    let out = thrice(mid.clone()).run(29_000).await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 3]);
    let said = [
        user("one"),
        HistoryEntry::agent("Got one."),
        user("two"),
        HistoryEntry::agent("Got two."),
    ];
    assert_eq!(
        mid.requests(),
        [
            text("one"),
            history(&said[..2]),
            text("two"),
            history(&said),
            text("three"),
        ]
    );
}

/// Runs three turns and returns what the middle was sent, for a voice that goes wrong in the
/// first turn: it speaks `phrases` phrases of 100 ms and then fails or goes quiet.
async fn after_a_bad_first_turn(phrases: usize, fails: bool) -> (Vec<MidInput>, Outcome) {
    let mid = answering_mid();
    let out = Setup {
        tts: tts(move |n, input| {
            let speech = voice(input, 80, 1600, RATE);
            if n > 0 {
                return speech;
            }
            let end = futures::stream::once(async move {
                sleep(ms(if fails { 200 } else { 600_000 })).await;
                Err(backend("x"))
            });
            speech.take(phrases).chain(end).boxed()
        }),
        ..thrice(mid.clone())
    }
    .run(29_000)
    .await;
    assert_eq!(out.outcomes()[1..], vec![TurnOutcome::Completed; 2]);
    (mid.requests(), out)
}

#[tokio::test(start_paused = true)]
async fn only_what_was_heard_of_a_reply_cut_short_is_sent() {
    for fails in [true, false] {
        let (requests, out) = after_a_bad_first_turn(1, fails).await;
        let first = if fails {
            TurnOutcome::Failed {
                stage: EngineStage::Tts,
                error: backend("x"),
            }
        } else {
            timed_out(EngineStage::Tts, 1500)
        };
        assert_eq!(out.outcomes()[0], first);
        let kept = [user("one"), HistoryEntry::interrupted_agent("Got one.")];
        assert_eq!(requests[1..3], [history(&kept), text("two")], "{fails}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_nobody_heard_leaves_two_questions_in_a_row() {
    for fails in [true, false] {
        let (requests, _) = after_a_bad_first_turn(0, fails).await;
        let kept = [user("one"), user("two"), HistoryEntry::agent("Got two.")];
        assert_eq!(
            requests,
            [
                text("one"),
                history(&kept[..1]),
                text("two"),
                history(&kept),
                text("three"),
            ],
            "{fails}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_turn_without_words_adds_nothing() {
    let mid = answering_mid();
    let out = Setup {
        stt: stt(|n, audio| {
            let words = if n == 0 { " " } else { WORDS[n] };
            timed(drained(audio), vec![(50, Ok(heard(words)))])
        }),
        ..thrice(mid.clone())
    }
    .run(29_000)
    .await;
    assert_eq!(out.outcomes()[0], TurnOutcome::NoSpeech);
    let kept = [user("two"), HistoryEntry::agent("Got two.")];
    assert_eq!(mid.requests(), [text("two"), history(&kept), text("three")]);
}

#[tokio::test(start_paused = true)]
async fn the_history_and_the_text_are_events_of_the_same_turn() {
    let (seen, log) = std::sync::mpsc::channel();
    let mid = mid(move |_, input| {
        let seen = seen.clone();
        let asked = async move {
            let events: Vec<Event<MidInput>> = input.collect().await;
            let turn = events[0].turn_id;
            let ids = events.iter().map(|event| (event.turn_id.0, event.seq));
            seen.send(ids.collect::<Vec<_>>()).unwrap();
            turn
        };
        timed(asked, vec![(100, Ok(delta("Yes."))), (0, Ok(done()))])
    });
    let out = Setup {
        mid,
        ..thrice(answering_mid())
    }
    .run(17_000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
    let seen: Vec<_> = log.try_iter().collect();
    assert_eq!(seen, [vec![(0, 0)], vec![(1, 0), (1, 1)]]);
}

#[tokio::test(start_paused = true)]
async fn a_new_call_starts_without_the_turns_of_the_last_one() {
    let mid = answering_mid();
    let mut engine = HalfDuplexEngine::new(
        counting_stt(),
        mid.clone(),
        speaking_tts(),
        LoudVad,
        options(),
    )
    .unwrap();
    for turn in ["one", "two"] {
        let mut device = FakeDevice::new(DeviceConfig::new(RATE, FRAME)).with_input_fn(|index| {
            if (8000..16_000).contains(&index) {
                0.5
            } else {
                0.0
            }
        });
        let mut audio = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
        let stop = CancelToken::new();
        let world = async {
            for _ in 0..400 {
                sleep(ms(10)).await;
                device.advance(ms(10));
            }
            stop.cancel();
            std::future::pending::<()>().await;
        };
        let said = tokio::select! {
            () = world => unreachable!(),
            history = engine.run(&mut audio, &stop, |_| {}) => history.unwrap(),
        };
        let reply = HistoryEntry::agent(format!("Got {turn}."));
        assert_eq!(said.entries(), [user(turn), reply]);
    }
    assert_eq!(mid.requests(), [text("one"), text("two")]);
}
