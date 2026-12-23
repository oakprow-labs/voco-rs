mod common;

use common::*;
use serde_json::{Value, json};
use voco_agui::{AguiEvent, AguiMapper, CustomEvent, Heard};
use voco_core::{HeardTextTracker, PlayedUpTo, TurnId, Usage};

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

fn heard(turn: u64, text: &str) -> Value {
    json!({"type": "CUSTOM", "name": "voco.heard", "value": {"turnId": turn, "text": text}})
}

fn message_end(turn: u64) -> Value {
    json!({"type": "TEXT_MESSAGE_END", "messageId": format!("turn-{turn}-text")})
}

#[test]
fn heard_text_comes_before_the_events_that_cancel_closes_the_run_with() {
    let mut m = mapper();
    let mut out = m.mid(&text(0, 0, "Hello there, friend"));
    let tail_start = out.len();
    out.extend(m.heard(TurnId(0), "Hello there,"));
    out.extend(m.cancel_turn(TurnId(0)));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        out[tail_start..],
        [
            heard(0, "Hello there,"),
            message_end(0),
            finished(0, "cancelled")
        ]
    );
}

#[test]
fn heard_text_leaves_the_message_open() {
    let mut m = mapper();
    m.mid(&text(0, 0, "a"));
    assert_eq!(values(m.heard(TurnId(0), "a")), vec![heard(0, "a")]);
    assert_eq!(
        values(m.mid(&mid_done(0, 1, Usage::default()))),
        vec![message_end(0)]
    );
}

#[test]
fn empty_heard_text_is_sent() {
    let mut m = mapper();
    m.mid(&text(0, 0, "Hi"));
    assert_eq!(values(m.heard(TurnId(0), "")), vec![heard(0, "")]);
}

#[test]
fn heard_text_in_a_run_without_a_message_is_sent() {
    let mut m = mapper();
    m.start_turn(TurnId(3));
    assert_eq!(values(m.heard(TurnId(3), "")), vec![heard(3, "")]);
}

#[test]
fn heard_text_cut_at_a_chunk_is_sent_unchanged() {
    let reply = "Caf\u{e9} is open. Come in.";
    let cut = "Caf\u{e9} is open. ";
    let mut tracker = HeardTextTracker::new();
    tracker.push_text(reply);
    tracker.push_audio(160, 0..cut.len()).unwrap();
    tracker.push_audio(160, cut.len()..reply.len()).unwrap();

    let mut m = mapper();
    m.mid(&text(0, 0, reply));
    assert_eq!(
        values(m.heard(TurnId(0), tracker.heard_text(PlayedUpTo(319)))),
        vec![heard(0, cut)]
    );
}

#[test]
fn heard_text_of_a_closed_turn_is_dropped() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    m.cancel_turn(TurnId(0));
    assert_eq!(values(m.heard(TurnId(0), "late")), none());

    m.start_turn(TurnId(1));
    m.finish_turn(TurnId(1));
    assert_eq!(values(m.heard(TurnId(1), "late")), none());

    m.mid(&mid_error(2, 0, "boom"));
    assert_eq!(values(m.heard(TurnId(2), "late")), none());
}

#[test]
fn heard_text_after_both_stages_are_done_is_dropped() {
    let mut m = mapper();
    m.mid(&text(0, 0, "Hi"));
    m.mid(&mid_done(0, 1, Usage::default()));
    m.tts(&tts_done(0, 0));
    assert_eq!(values(m.heard(TurnId(0), "H")), none());
}

#[test]
fn heard_text_of_an_unknown_turn_opens_no_run() {
    let mut m = mapper();
    assert_eq!(values(m.heard(TurnId(0), "x")), none());
    assert_eq!(values(m.start_turn(TurnId(0))), vec![run_started(0)]);
}

#[test]
fn heard_text_of_another_turn_does_not_cancel_the_open_run() {
    let mut m = mapper();
    m.mid(&text(1, 0, "a"));
    assert_eq!(values(m.heard(TurnId(0), "x")), none());
    assert_eq!(values(m.heard(TurnId(2), "x")), none());
    assert_eq!(
        values(m.cancel_turn(TurnId(1))),
        vec![message_end(1), finished(1, "cancelled")]
    );
}

#[test]
fn heard_text_after_a_later_turn_began_is_dropped() {
    let mut m = mapper();
    m.mid(&text(0, 0, "long answer"));
    m.stt(&stt_partial(1, 0, "wait"));
    assert_eq!(values(m.heard(TurnId(0), "long")), none());
}

#[test]
fn interrupted_turn_and_the_next_one_form_one_valid_stream() {
    let mut m = mapper();
    let mut out = m.mid(&text(0, 0, "long answer"));
    out.extend(m.heard(TurnId(0), "long "));
    out.extend(m.cancel_turn(TurnId(0)));
    out.extend(m.mid(&text(1, 0, "Sure")));
    out.extend(m.finish_turn(TurnId(1)));
    assert_valid_stream(&json(&out));
}

#[test]
fn heard_event_round_trips() {
    let event = round_trip(heard(7, "hel"));
    assert_eq!(
        event,
        AguiEvent::Custom(CustomEvent::Heard(Heard::new(7, "hel")))
    );
}

#[test]
fn heard_with_a_missing_or_mistyped_field_does_not_deserialise() {
    for value in [
        json!({"turnId": 1}),
        json!({"text": "a"}),
        json!({"turnId": "1", "text": "a"}),
        json!({"turnId": 1, "text": null}),
    ] {
        let doc = json!({"type": "CUSTOM", "name": "voco.heard", "value": value});
        assert!(serde_json::from_value::<AguiEvent>(doc).is_err());
    }
}
