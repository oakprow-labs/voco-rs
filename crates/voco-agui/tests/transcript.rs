mod common;

use common::*;
use serde_json::{Value, json};
use voco_agui::{AguiEvent, AguiMapper, CustomEvent, Transcript};
use voco_core::{Event, SttEvent, TurnId, Usage};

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

fn transcript(turn: u64, text: &str) -> Value {
    json!({"type": "CUSTOM", "name": "voco.transcript", "value": {"text": text, "final": true, "turnId": turn}})
}

fn content(turn: u64, delta: &str) -> Value {
    json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": format!("turn-{turn}-text"), "delta": delta})
}

#[test]
fn final_transcript_is_a_custom_event_with_camel_case_value() {
    let mut m = mapper();
    m.start_turn(TurnId(4));
    let events = values(m.stt(&stt_final(4, 0, "what time is it")));
    assert_eq!(
        events,
        vec![json!({
            "type": "CUSTOM",
            "name": "voco.transcript",
            "value": {"text": "what time is it", "final": true, "turnId": 4}
        })]
    );
}

#[test]
fn final_transcript_before_any_other_event_opens_the_run_first() {
    let mut m = mapper();
    assert_eq!(
        values(m.stt(&stt_final(0, 0, "hi"))),
        vec![run_started(0), transcript(0, "hi")]
    );
}

#[test]
fn final_transcript_comes_before_the_reply_text_in_one_valid_stream() {
    let mut m = mapper();
    let mut out = Vec::new();
    out.extend(m.stt(&stt_final(0, 0, "hello")));
    out.extend(m.mid(&text(0, 0, "Hi")));
    out.extend(m.mid(&mid_done(0, 1, Usage::default())));
    out.extend(m.tts(&tts_done(0, 0)));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        out,
        vec![
            run_started(0),
            transcript(0, "hello"),
            json!({"type": "TEXT_MESSAGE_START", "messageId": "turn-0-text", "role": "assistant"}),
            content(0, "Hi"),
            json!({"type": "TEXT_MESSAGE_END", "messageId": "turn-0-text"}),
            finished(0, "success"),
        ]
    );
}

#[test]
fn final_transcript_inside_an_open_message_leaves_the_message_open() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(
        values(m.stt(&stt_final(0, 0, "and also"))),
        vec![transcript(0, "and also")]
    );
    assert_eq!(values(m.mid(&text(0, 1, "b"))), vec![content(0, "b")]);
}

#[test]
fn final_transcript_of_a_new_turn_cancels_the_open_run_first() {
    let mut m = mapper();
    let mut out = m.mid(&text(0, 0, "long answer"));
    out.extend(m.stt(&stt_final(1, 0, "stop")));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        out,
        vec![
            run_started(0),
            json!({"type": "TEXT_MESSAGE_START", "messageId": "turn-0-text", "role": "assistant"}),
            content(0, "long answer"),
            json!({"type": "TEXT_MESSAGE_END", "messageId": "turn-0-text"}),
            finished(0, "cancelled"),
            run_started(1),
            transcript(1, "stop"),
        ]
    );
}

#[test]
fn final_transcript_of_a_closed_turn_is_dropped() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    m.cancel_turn(TurnId(0));
    assert_eq!(values(m.stt(&stt_final(0, 0, "late"))), none());

    m.mid(&mid_done(1, 0, Usage::default()));
    m.tts(&tts_done(1, 0));
    assert_eq!(values(m.stt(&stt_final(1, 0, "late"))), none());

    m.start_turn(TurnId(2));
    m.finish_turn(TurnId(2));
    assert_eq!(values(m.stt(&stt_final(2, 0, "late"))), none());
}

#[test]
fn final_transcript_after_a_run_error_is_dropped() {
    let mut m = mapper();
    m.mid(&mid_error(0, 0, "boom"));
    assert_eq!(values(m.stt(&stt_final(0, 0, "late"))), none());
}

#[test]
fn empty_final_transcript_is_dropped_and_opens_no_run() {
    let mut m = mapper();
    assert_eq!(values(m.stt(&stt_final(0, 0, ""))), none());
    assert_eq!(values(m.start_turn(TurnId(0))), vec![run_started(0)]);
    assert_eq!(values(m.stt(&stt_final(0, 1, ""))), none());
}

#[test]
fn empty_final_transcript_does_not_cancel_the_open_run() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(values(m.stt(&stt_final(1, 0, ""))), none());
    assert_eq!(values(m.mid(&text(0, 1, "b"))), vec![content(0, "b")]);
}

#[test]
fn one_space_final_transcript_is_sent() {
    let mut m = mapper();
    assert_eq!(
        values(m.stt(&stt_final(0, 0, " "))),
        vec![run_started(0), transcript(0, " ")]
    );
}

#[test]
fn partials_and_other_stt_events_produce_nothing_and_open_no_run() {
    let mut m = mapper();
    let others = [
        stt_partial(0, 0, "wha"),
        stt_partial(0, 1, ""),
        Event::new(TurnId(0), 2, SttEvent::SpeechStarted),
        Event::new(TurnId(0), 3, SttEvent::SpeechStopped),
        Event::new(TurnId(0), 4, SttEvent::Revision { replaces_from: 0 }),
        Event::new(TurnId(0), 5, SttEvent::EndOfTurnHint { p: 0.9 }),
    ];
    for event in &others {
        assert_eq!(values(m.stt(event)), none(), "{event:?}");
    }
    assert_eq!(values(m.start_turn(TurnId(0))), vec![run_started(0)]);
    for event in &others {
        assert_eq!(values(m.stt(event)), none(), "{event:?}");
    }
}

#[test]
fn partial_of_a_new_turn_does_not_cancel_the_open_run() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(values(m.stt(&stt_partial(1, 0, "wait"))), none());
    assert_eq!(values(m.mid(&text(0, 1, "b"))), vec![content(0, "b")]);
}

#[test]
fn transcript_event_round_trips() {
    let doc = transcript(7, "hello");
    let event = round_trip(doc);
    assert_eq!(
        event,
        AguiEvent::Custom(CustomEvent::Transcript(Transcript::new("hello", true, 7)))
    );
}

#[test]
fn partial_transcript_value_serialises_final_false() {
    let event = AguiEvent::Custom(CustomEvent::Transcript(Transcript::new("he", false, 1)));
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({"type": "CUSTOM", "name": "voco.transcript", "value": {"text": "he", "final": false, "turnId": 1}})
    );
}

#[test]
fn unknown_custom_name_is_rejected() {
    let doc = json!({"type": "CUSTOM", "name": "other.thing", "value": {}});
    assert!(serde_json::from_value::<AguiEvent>(doc).is_err());
}

#[test]
fn transcript_value_with_a_missing_field_is_rejected() {
    let doc =
        json!({"type": "CUSTOM", "name": "voco.transcript", "value": {"text": "x", "turnId": 0}});
    assert!(serde_json::from_value::<AguiEvent>(doc).is_err());
}

#[test]
fn transcript_turn_id_keeps_the_full_u64_range() {
    let mut m = mapper();
    let events = values(m.stt(&stt_final(u64::MAX, 0, "x")));
    assert_eq!(events[1]["value"]["turnId"], json!(u64::MAX));
}
