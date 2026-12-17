mod common;

use common::*;
use serde_json::{Value, json};
use voco_agui::{AguiEvent, AguiMapper};
use voco_core::{AudioFrame, Event, MidOutput, TurnId, Usage};

fn values(events: Vec<AguiEvent>) -> Vec<Value> {
    json(&events)
}

fn mapper() -> AguiMapper {
    AguiMapper::new("s0")
}

fn run_started(turn: u64) -> Value {
    json!({"type": "RUN_STARTED", "threadId": "s0", "runId": format!("turn-{turn}")})
}

fn message_start(turn: u64) -> Value {
    json!({"type": "TEXT_MESSAGE_START", "messageId": format!("turn-{turn}-text"), "role": "assistant"})
}

fn content(turn: u64, delta: &str) -> Value {
    json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": format!("turn-{turn}-text"), "delta": delta})
}

fn message_end(turn: u64) -> Value {
    json!({"type": "TEXT_MESSAGE_END", "messageId": format!("turn-{turn}-text")})
}

fn finished(turn: u64, outcome: &str) -> Value {
    json!({"type": "RUN_FINISHED", "threadId": "s0", "runId": format!("turn-{turn}"), "outcome": {"type": outcome}})
}

#[test]
fn thread_id_is_kept() {
    assert_eq!(AguiMapper::new("thread-7").thread_id(), "thread-7");
}

#[test]
fn start_turn_opens_one_run() {
    let mut m = mapper();
    assert_eq!(values(m.start_turn(TurnId(0))), vec![run_started(0)]);
    assert_eq!(values(m.start_turn(TurnId(0))), Vec::<Value>::new());
}

#[test]
fn first_text_delta_opens_the_run_and_the_message() {
    let mut m = mapper();
    assert_eq!(
        values(m.mid(&text(0, 0, "Hel"))),
        vec![run_started(0), message_start(0), content(0, "Hel")]
    );
    assert_eq!(values(m.mid(&text(0, 1, "lo"))), vec![content(0, "lo")]);
}

#[test]
fn text_delta_after_start_turn_opens_only_the_message() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(
        values(m.mid(&text(0, 0, "a"))),
        vec![message_start(0), content(0, "a")]
    );
}

#[test]
fn empty_text_delta_emits_no_text_event() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(values(m.mid(&text(0, 0, ""))), Vec::<Value>::new());
    assert_eq!(
        values(m.mid(&text(0, 1, "x"))),
        vec![message_start(0), content(0, "x")]
    );
    assert_eq!(values(m.mid(&text(0, 2, ""))), Vec::<Value>::new());
    assert_eq!(values(m.mid(&text(0, 3, "y"))), vec![content(0, "y")]);
}

#[test]
fn empty_text_delta_of_a_new_turn_opens_only_the_run() {
    let mut m = mapper();
    assert_eq!(values(m.mid(&text(0, 0, ""))), vec![run_started(0)]);
}

#[test]
fn one_character_delta_is_mapped() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(
        values(m.mid(&text(0, 0, " "))),
        vec![message_start(0), content(0, " ")]
    );
}

#[test]
fn mid_done_closes_the_message_and_tts_done_finishes_the_run() {
    let mut m = mapper();
    m.mid(&text(0, 0, "hi"));
    assert_eq!(
        values(m.mid(&mid_done(0, 1, Usage::default()))),
        vec![message_end(0)]
    );
    assert_eq!(values(m.tts(&audio(0, 0, 0..2))), Vec::<Value>::new());
    assert_eq!(values(m.tts(&tts_done(0, 1))), vec![finished(0, "success")]);
}

#[test]
fn mid_done_without_text_closes_no_message() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(
        values(m.mid(&mid_done(0, 0, Usage::default()))),
        Vec::<Value>::new()
    );
    assert_eq!(values(m.tts(&tts_done(0, 0))), vec![finished(0, "success")]);
}

#[test]
fn tts_done_before_mid_done_waits_for_mid_done() {
    let mut m = mapper();
    m.mid(&text(0, 0, "hi"));
    assert_eq!(values(m.tts(&tts_done(0, 0))), Vec::<Value>::new());
    assert_eq!(
        values(m.mid(&mid_done(0, 1, Usage::default()))),
        vec![message_end(0), finished(0, "success")]
    );
}

#[test]
fn usage_is_reported_on_run_finished() {
    let mut m = mapper();
    m.mid(&text(0, 0, "hi"));
    m.mid(&mid_done(0, 1, Usage::new(12, 5)));
    let events = values(m.tts(&tts_done(0, 0)));
    assert_eq!(
        events,
        vec![json!({
            "type": "RUN_FINISHED", "threadId": "s0", "runId": "turn-0",
            "outcome": {"type": "success"},
            "usage": [{"inputTokens": 12, "outputTokens": 5, "totalTokens": 17}]
        })]
    );
}

#[test]
fn all_zero_usage_is_left_out() {
    let mut m = mapper();
    m.mid(&mid_done(0, 0, Usage::new(0, 0)));
    let events = values(m.tts(&tts_done(0, 0)));
    assert!(events[0].get("usage").is_none(), "{events:?}");
}

#[test]
fn usage_with_one_nonzero_count_reports_both_counts() {
    let mut m = mapper();
    m.mid(&mid_done(0, 0, Usage::new(0, 1)));
    let events = values(m.tts(&tts_done(0, 0)));
    assert_eq!(
        events[0]["usage"],
        json!([{"inputTokens": 0, "outputTokens": 1, "totalTokens": 1}])
    );
}

#[test]
fn usage_total_is_left_out_when_it_overflows() {
    let mut m = mapper();
    m.mid(&mid_done(0, 0, Usage::new(u64::MAX, 1)));
    let events = values(m.tts(&tts_done(0, 0)));
    assert_eq!(
        events[0]["usage"],
        json!([{"inputTokens": u64::MAX, "outputTokens": 1}])
    );
}

#[test]
fn finish_turn_ends_a_text_only_turn() {
    let mut m = mapper();
    m.mid(&text(0, 0, "hi"));
    m.mid(&mid_done(0, 1, Usage::default()));
    assert_eq!(
        values(m.finish_turn(TurnId(0))),
        vec![finished(0, "success")]
    );
    assert_eq!(values(m.finish_turn(TurnId(0))), Vec::<Value>::new());
}

#[test]
fn finish_turn_closes_an_open_message_first() {
    let mut m = mapper();
    m.mid(&text(0, 0, "hi"));
    assert_eq!(
        values(m.finish_turn(TurnId(0))),
        vec![message_end(0), finished(0, "success")]
    );
}

#[test]
fn finish_turn_of_an_unknown_turn_emits_nothing() {
    let mut m = mapper();
    assert_eq!(values(m.finish_turn(TurnId(3))), Vec::<Value>::new());
}

#[test]
fn cancel_mid_stream_closes_the_message_and_finishes_as_cancelled() {
    let mut m = mapper();
    m.mid(&text(0, 0, "Hel"));
    let events = values(m.cancel_turn(TurnId(0)));
    assert_eq!(events, vec![message_end(0), finished(0, "cancelled")]);
    assert!(events.iter().all(|event| event["type"] != "RUN_ERROR"));
}

#[test]
fn events_of_a_cancelled_turn_are_dropped() {
    let mut m = mapper();
    m.mid(&text(0, 0, "Hel"));
    m.cancel_turn(TurnId(0));
    assert_eq!(values(m.mid(&text(0, 1, "lo"))), Vec::<Value>::new());
    assert_eq!(
        values(m.mid(&mid_done(0, 2, Usage::default()))),
        Vec::<Value>::new()
    );
    assert_eq!(values(m.tts(&audio(0, 0, 0..3))), Vec::<Value>::new());
    assert_eq!(values(m.tts(&tts_done(0, 1))), Vec::<Value>::new());
    assert_eq!(values(m.cancel_turn(TurnId(0))), Vec::<Value>::new());
    assert_eq!(values(m.start_turn(TurnId(0))), Vec::<Value>::new());
}

#[test]
fn cancel_during_speech_keeps_the_usage() {
    let mut m = mapper();
    m.mid(&text(0, 0, "hi"));
    m.mid(&mid_done(0, 1, Usage::new(3, 4)));
    m.tts(&audio(0, 0, 0..2));
    assert_eq!(
        values(m.cancel_turn(TurnId(0))),
        vec![json!({
            "type": "RUN_FINISHED", "threadId": "s0", "runId": "turn-0",
            "outcome": {"type": "cancelled"},
            "usage": [{"inputTokens": 3, "outputTokens": 4, "totalTokens": 7}]
        })]
    );
}

#[test]
fn cancel_of_a_started_turn_with_no_output() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(
        values(m.cancel_turn(TurnId(0))),
        vec![finished(0, "cancelled")]
    );
}

#[test]
fn cancel_of_an_unknown_turn_emits_nothing() {
    let mut m = mapper();
    assert_eq!(values(m.cancel_turn(TurnId(0))), Vec::<Value>::new());
    m.start_turn(TurnId(1));
    assert_eq!(values(m.cancel_turn(TurnId(2))), Vec::<Value>::new());
}

#[test]
fn cancel_after_the_run_finished_emits_nothing() {
    let mut m = mapper();
    m.mid(&mid_done(0, 0, Usage::default()));
    m.tts(&tts_done(0, 0));
    assert_eq!(values(m.cancel_turn(TurnId(0))), Vec::<Value>::new());
}

#[test]
fn mid_error_is_a_run_error() {
    let mut m = mapper();
    m.mid(&text(0, 0, "Hel"));
    assert_eq!(
        values(m.mid(&mid_error(0, 1, "the turn stopped unexpectedly"))),
        vec![
            json!({"type": "RUN_ERROR", "message": "the turn stopped unexpectedly", "code": "mid_error"})
        ]
    );
    assert_eq!(values(m.mid(&text(0, 2, "lo"))), Vec::<Value>::new());
    assert_eq!(values(m.tts(&tts_done(0, 0))), Vec::<Value>::new());
    assert_eq!(values(m.cancel_turn(TurnId(0))), Vec::<Value>::new());
    assert_eq!(values(m.finish_turn(TurnId(0))), Vec::<Value>::new());
}

#[test]
fn mid_error_as_the_first_event_opens_the_run() {
    let mut m = mapper();
    assert_eq!(
        values(m.mid(&mid_error(0, 0, "boom"))),
        vec![
            run_started(0),
            json!({"type": "RUN_ERROR", "message": "boom", "code": "mid_error"})
        ]
    );
}

#[test]
fn a_turn_after_an_error_starts_a_new_run() {
    let mut m = mapper();
    m.mid(&mid_error(0, 0, "boom"));
    assert_eq!(
        values(m.mid(&text(1, 0, "ok"))),
        vec![run_started(1), message_start(1), content(1, "ok")]
    );
}

#[test]
fn tool_call_maps_to_start_args_end_under_the_message() {
    let mut m = mapper();
    m.mid(&text(0, 0, "Let me look."));
    assert_eq!(
        values(m.mid(&tool_call(0, 1, "call-1", "lookup", r#"{"q":"rust"}"#))),
        vec![
            json!({"type": "TOOL_CALL_START", "toolCallId": "call-1", "toolCallName": "lookup", "parentMessageId": "turn-0-text"}),
            json!({"type": "TOOL_CALL_ARGS", "toolCallId": "call-1", "delta": r#"{"q":"rust"}"#}),
            json!({"type": "TOOL_CALL_END", "toolCallId": "call-1"}),
        ]
    );
}

#[test]
fn tool_call_without_text_has_no_parent_and_empty_arguments_have_no_args_event() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    assert_eq!(
        values(m.mid(&tool_call(0, 0, "c", "now", ""))),
        vec![
            json!({"type": "TOOL_CALL_START", "toolCallId": "c", "toolCallName": "now"}),
            json!({"type": "TOOL_CALL_END", "toolCallId": "c"}),
        ]
    );
}

#[test]
fn mid_audio_and_tts_audio_are_not_mapped() {
    let mut m = mapper();
    m.start_turn(TurnId(0));
    let frame = Event::new(
        TurnId(0),
        0,
        MidOutput::AudioFrame {
            frame: AudioFrame::new(vec![0.0; 10], 24_000),
        },
    );
    assert_eq!(values(m.mid(&frame)), Vec::<Value>::new());
    assert_eq!(values(m.tts(&audio(0, 0, 0..0))), Vec::<Value>::new());
}

#[test]
fn audio_of_a_new_turn_opens_the_run() {
    let mut m = mapper();
    assert_eq!(values(m.tts(&audio(0, 0, 0..1))), vec![run_started(0)]);
}

#[test]
fn a_new_turn_cancels_the_open_run_first() {
    let mut m = mapper();
    m.mid(&text(0, 0, "first"));
    assert_eq!(
        values(m.mid(&text(1, 0, "second"))),
        vec![
            message_end(0),
            finished(0, "cancelled"),
            run_started(1),
            message_start(1),
            content(1, "second"),
        ]
    );
    assert_eq!(values(m.mid(&text(0, 1, " more"))), Vec::<Value>::new());
    assert_eq!(values(m.tts(&audio(0, 0, 0..5))), Vec::<Value>::new());
    assert_eq!(values(m.mid(&text(1, 1, "!"))), vec![content(1, "!")]);
}

#[test]
fn interleaved_turns_form_a_valid_stream() {
    let mut m = mapper();
    let mut out = Vec::new();
    out.extend(m.mid(&text(0, 0, "a")));
    out.extend(m.tts(&audio(0, 0, 0..1)));
    out.extend(m.mid(&text(1, 0, "b")));
    out.extend(m.mid(&text(0, 1, "c")));
    out.extend(m.tts(&audio(1, 0, 0..1)));
    out.extend(m.mid(&mid_done(0, 2, Usage::default())));
    out.extend(m.tts(&tts_done(0, 1)));
    out.extend(m.mid(&mid_done(1, 1, Usage::default())));
    out.extend(m.tts(&tts_done(1, 1)));
    out.extend(m.mid(&text(2, 0, "d")));
    out.extend(m.cancel_turn(TurnId(2)));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        out,
        vec![
            run_started(0),
            message_start(0),
            content(0, "a"),
            message_end(0),
            finished(0, "cancelled"),
            run_started(1),
            message_start(1),
            content(1, "b"),
            message_end(1),
            finished(1, "success"),
            run_started(2),
            message_start(2),
            content(2, "d"),
            message_end(2),
            finished(2, "cancelled"),
        ]
    );
}

#[test]
fn a_turn_after_a_finished_run_opens_only_its_run() {
    let mut m = mapper();
    m.mid(&mid_done(0, 0, Usage::default()));
    m.tts(&tts_done(0, 0));
    assert_eq!(values(m.start_turn(TurnId(1))), vec![run_started(1)]);
}

#[test]
fn unicode_text_passes_through_unchanged() {
    let mut m = mapper();
    let pieces = [
        "h\u{e9}llo ",
        "\u{1f44b}\u{1f3fd}",
        "\u{65e5}\u{672c}",
        "e\u{301}",
        "\"\\\n\t\u{0}",
    ];
    let mut deltas = Vec::new();
    for (seq, piece) in pieces.iter().enumerate() {
        for event in m.mid(&text(0, seq as u64, piece)) {
            if let AguiEvent::TextMessageContent { delta, .. } = event {
                deltas.push(delta);
            }
        }
    }
    assert_eq!(deltas, pieces);
    let wire = serde_json::to_string(&m.mid(&text(0, 9, pieces[4]))).unwrap();
    let back: Vec<AguiEvent> = serde_json::from_str(&wire).unwrap();
    assert_eq!(
        back,
        vec![AguiEvent::TextMessageContent {
            message_id: "turn-0-text".to_owned(),
            delta: pieces[4].to_owned()
        }]
    );
}

#[test]
fn very_long_text_is_one_delta() {
    let mut m = mapper();
    let long = "\u{1f50a}abc".repeat(256 * 1024);
    let events = m.mid(&text(0, 0, &long));
    let wire = serde_json::to_string(&events).unwrap();
    let back: Vec<AguiEvent> = serde_json::from_str(&wire).unwrap();
    assert_eq!(back, events);
    assert_eq!(
        back[2],
        AguiEvent::TextMessageContent {
            message_id: "turn-0-text".to_owned(),
            delta: long
        }
    );
}

#[test]
fn a_mid_error_mid_message_forms_a_valid_stream() {
    let mut m = mapper();
    let mut out = Vec::new();
    out.extend(m.mid(&text(0, 0, "Hel")));
    out.extend(m.mid(&mid_error(0, 1, "the turn stopped unexpectedly")));
    out.extend(m.mid(&text(0, 2, "lo")));
    out.extend(m.mid(&text(1, 0, "Hi")));
    out.extend(m.mid(&mid_done(1, 1, Usage::default())));
    out.extend(m.tts(&tts_done(1, 0)));
    let out = json(&out);
    assert_valid_stream(&out);
    assert_eq!(
        out,
        vec![
            run_started(0),
            message_start(0),
            content(0, "Hel"),
            json!({"type": "RUN_ERROR", "message": "the turn stopped unexpectedly", "code": "mid_error"}),
            run_started(1),
            message_start(1),
            content(1, "Hi"),
            message_end(1),
            finished(1, "success"),
        ]
    );
}

const CLOSED_TURNS_KEPT: u64 = 1024;

fn close_turns(m: &mut AguiMapper, turns: std::ops::Range<u64>) {
    for turn in turns {
        m.start_turn(TurnId(turn));
        m.finish_turn(TurnId(turn));
    }
}

#[test]
fn late_event_of_the_latest_closed_turn_is_dropped() {
    let mut m = mapper();
    close_turns(&mut m, 0..3);
    assert!(m.mid(&text(2, 5, "late")).is_empty());
}

#[test]
fn late_event_of_an_older_closed_turn_is_dropped() {
    let mut m = mapper();
    close_turns(&mut m, 0..3);
    assert!(m.mid(&text(0, 5, "late")).is_empty());
    assert!(m.mid(&text(1, 5, "late")).is_empty());
}

#[test]
fn events_of_a_new_turn_flow_after_many_closed_turns() {
    let mut m = mapper();
    close_turns(&mut m, 0..CLOSED_TURNS_KEPT + 10);
    let turn = CLOSED_TURNS_KEPT + 10;
    assert_eq!(
        values(m.mid(&text(turn, 0, "hi"))),
        vec![run_started(turn), message_start(turn), content(turn, "hi")]
    );
}

#[test]
fn the_most_recent_closed_turns_up_to_the_bound_are_remembered() {
    let mut m = mapper();
    close_turns(&mut m, 0..CLOSED_TURNS_KEPT + 1);
    // Turns 1..=1024 are the 1024 most recent: the oldest of them, exactly at the bound, is dropped.
    assert!(m.mid(&text(1, 5, "late")).is_empty());
    assert!(m.mid(&text(2, 5, "late")).is_empty());
    assert!(m.mid(&text(CLOSED_TURNS_KEPT, 5, "late")).is_empty());
}

#[test]
fn a_turn_closed_more_than_the_bound_ago_is_forgotten() {
    let mut m = mapper();
    close_turns(&mut m, 0..CLOSED_TURNS_KEPT + 1);
    // Turn 0 is one past the bound, so it is no longer dropped and opens a run again.
    assert_eq!(
        values(m.mid(&text(0, 5, "late"))),
        vec![run_started(0), message_start(0), content(0, "late")]
    );
}

#[test]
fn exactly_the_bound_of_closed_turns_forgets_nothing() {
    let mut m = mapper();
    close_turns(&mut m, 0..CLOSED_TURNS_KEPT);
    assert!(m.mid(&text(0, 5, "late")).is_empty());
}

#[test]
fn a_closed_turn_that_is_seen_again_is_not_counted_twice() {
    let mut m = mapper();
    close_turns(&mut m, 0..CLOSED_TURNS_KEPT);
    for _ in 0..50 {
        assert!(m.mid(&text(0, 5, "late")).is_empty());
        assert!(m.finish_turn(TurnId(0)).is_empty());
    }
    assert!(m.mid(&text(0, 6, "late")).is_empty());
}
