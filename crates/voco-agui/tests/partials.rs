mod common;

use common::*;
use serde_json::{Value, json};
use voco_agui::{AguiEvent, AguiMapper, CustomEvent, Playback, Transcript};
use voco_core::{Event, PlayedUpTo, SttEvent, TurnId, Usage};

fn values(events: Vec<AguiEvent>) -> Vec<Value> {
    json(&events)
}

fn mapper() -> AguiMapper {
    AguiMapper::new("s0")
}

fn none() -> Vec<Value> {
    Vec::new()
}

fn run_started(turn: u64) -> Value {
    json!({"type": "RUN_STARTED", "threadId": "s0", "runId": format!("turn-{turn}")})
}

fn finished(turn: u64, outcome: &str) -> Value {
    json!({"type": "RUN_FINISHED", "threadId": "s0", "runId": format!("turn-{turn}"), "outcome": {"type": outcome}})
}

fn partial(turn: u64, text: &str) -> Value {
    json!({"type": "CUSTOM", "name": "voco.transcript", "value": {"text": text, "final": false, "turnId": turn}})
}

fn playback(turn: u64, frames: u64) -> Value {
    json!({"type": "CUSTOM", "name": "voco.playback", "value": {"turnId": turn, "playedFrames": frames}})
}

#[test]
fn partial_transcript_is_a_custom_event_with_final_false() {
    let mut m = mapper();
    m.start_turn(TurnId(4));
    assert_eq!(
        values(m.stt(&stt_partial(4, 0, "what ti"))),
        vec![partial(4, "what ti")]
    );
}

#[test]
fn partial_in_a_new_turn_opens_the_run_first() {
    let mut m = mapper();
    assert_eq!(
        values(m.stt(&stt_partial(0, 0, "hi"))),
        vec![run_started(0), partial(0, "hi")]
    );
}

#[test]
fn partial_of_a_new_turn_cancels_the_open_run_first() {
    let mut m = mapper();
    let mut out = m.mid(&text(0, 0, "long answer"));
    out.extend(m.stt(&stt_partial(1, 0, "wait")));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        &out[out.len() - 3..],
        [finished(0, "cancelled"), run_started(1), partial(1, "wait")]
    );
}

#[test]
fn partials_repeat_and_precede_the_final_in_one_valid_stream() {
    let mut m = mapper();
    let mut out = Vec::new();
    out.extend(m.stt(&stt_partial(0, 0, "wha")));
    out.extend(m.stt(&stt_partial(0, 1, "what")));
    out.extend(m.stt(&stt_final(0, 2, "what?")));
    out.extend(m.mid(&mid_done(0, 0, Usage::default())));
    out.extend(m.tts(&tts_done(0, 0)));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        out,
        vec![
            run_started(0),
            partial(0, "wha"),
            partial(0, "what"),
            json!({"type": "CUSTOM", "name": "voco.transcript", "value": {"text": "what?", "final": true, "turnId": 0}}),
            finished(0, "success"),
        ]
    );
}

#[test]
fn partial_inside_an_open_message_leaves_the_message_open() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(
        values(m.stt(&stt_partial(0, 0, "and"))),
        vec![partial(0, "and")]
    );
    assert_eq!(
        values(m.mid(&text(0, 1, "b"))),
        vec![json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": "turn-0-text", "delta": "b"})]
    );
}

#[test]
fn partial_after_the_turn_closed_is_dropped() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    m.cancel_turn(TurnId(0));
    assert_eq!(values(m.stt(&stt_partial(0, 0, "late"))), none());

    m.start_turn(TurnId(1));
    m.finish_turn(TurnId(1));
    assert_eq!(values(m.stt(&stt_partial(1, 0, "late"))), none());

    m.mid(&mid_error(2, 0, "boom"));
    assert_eq!(values(m.stt(&stt_partial(2, 0, "late"))), none());
}

#[test]
fn empty_partial_emits_nothing_and_opens_no_run() {
    let mut m = mapper();
    assert_eq!(values(m.stt(&stt_partial(0, 0, ""))), none());
    assert_eq!(values(m.start_turn(TurnId(0))), vec![run_started(0)]);
    assert_eq!(values(m.stt(&stt_partial(0, 1, ""))), none());
}

#[test]
fn empty_partial_does_not_cancel_the_open_run() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(values(m.stt(&stt_partial(1, 0, ""))), none());
    assert_eq!(values(m.start_turn(TurnId(0))), none());
}

#[test]
fn one_space_partial_is_sent() {
    let mut m = mapper();
    assert_eq!(
        values(m.stt(&stt_partial(0, 0, " "))),
        vec![run_started(0), partial(0, " ")]
    );
}

#[test]
fn playback_is_a_custom_event_with_camel_case_value() {
    let mut m = mapper();
    m.start_turn(TurnId(3));
    assert_eq!(
        values(m.playback(TurnId(3), PlayedUpTo(24_000))),
        vec![playback(3, 24_000)]
    );
}

#[test]
fn playback_in_a_new_turn_opens_the_run_first() {
    let mut m = mapper();
    assert_eq!(
        values(m.playback(TurnId(0), PlayedUpTo(1))),
        vec![run_started(0), playback(0, 1)]
    );
}

#[test]
fn playback_of_zero_and_of_the_largest_count_is_sent() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(
        values(m.playback(TurnId(0), PlayedUpTo(0))),
        vec![playback(0, 0)]
    );
    assert_eq!(
        values(m.playback(TurnId(0), PlayedUpTo(u64::MAX))),
        vec![playback(0, u64::MAX)]
    );
}

#[test]
fn playback_of_a_new_turn_cancels_the_open_run_first() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    let out = values(m.playback(TurnId(1), PlayedUpTo(5)));
    assert_eq!(
        out,
        vec![finished(0, "cancelled"), run_started(1), playback(1, 5)]
    );
}

#[test]
fn playback_inside_an_open_message_leaves_the_message_open() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(
        values(m.playback(TurnId(0), PlayedUpTo(9))),
        vec![playback(0, 9)]
    );
    assert_eq!(
        values(m.mid(&mid_done(0, 1, Usage::default()))),
        vec![json!({"type": "TEXT_MESSAGE_END", "messageId": "turn-0-text"})]
    );
}

#[test]
fn playback_after_the_turn_closed_is_dropped() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    m.cancel_turn(TurnId(0));
    assert_eq!(values(m.playback(TurnId(0), PlayedUpTo(1))), none());

    m.start_turn(TurnId(1));
    m.finish_turn(TurnId(1));
    assert_eq!(values(m.playback(TurnId(1), PlayedUpTo(1))), none());

    m.mid(&mid_error(2, 0, "boom"));
    assert_eq!(values(m.playback(TurnId(2), PlayedUpTo(1))), none());
}

#[test]
fn playback_stream_is_valid() {
    let mut m = mapper();
    let mut out = Vec::new();
    out.extend(m.mid(&text(0, 0, "Hi")));
    out.extend(m.playback(TurnId(0), PlayedUpTo(100)));
    out.extend(m.playback(TurnId(0), PlayedUpTo(200)));
    out.extend(m.cancel_turn(TurnId(0)));
    assert_valid_stream(&json(&out));
}

#[test]
fn partial_transcript_event_round_trips() {
    let event = round_trip(partial(7, "hel"));
    assert_eq!(
        event,
        AguiEvent::Custom(CustomEvent::Transcript(Transcript::new("hel", false, 7)))
    );
}

#[test]
fn playback_event_round_trips() {
    let event = round_trip(playback(7, u64::MAX));
    assert_eq!(
        event,
        AguiEvent::Custom(CustomEvent::Playback(Playback::new(7, u64::MAX)))
    );
}

#[test]
fn playback_with_a_missing_or_mistyped_field_does_not_deserialise() {
    for value in [
        json!({"turnId": 1}),
        json!({"playedFrames": 1}),
        json!({"turnId": "1", "playedFrames": 1}),
        json!({"turnId": 1, "playedFrames": -1}),
    ] {
        let doc = json!({"type": "CUSTOM", "name": "voco.playback", "value": value});
        assert!(serde_json::from_value::<AguiEvent>(doc).is_err());
    }
}
