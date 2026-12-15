mod common;

use common::{assert_valid_stream, round_trip};
use serde_json::json;
use voco_agui::{AguiEvent, RunOutcome, TextRole, TokenUsage};

#[test]
fn text_message_examples_from_the_ag_ui_docs_round_trip() {
    let start = round_trip(
        json!({"type": "TEXT_MESSAGE_START", "messageId": "msg-1", "role": "assistant"}),
    );
    assert_eq!(
        start,
        AguiEvent::TextMessageStart {
            message_id: "msg-1".to_owned(),
            role: Some(TextRole::Assistant)
        }
    );
    round_trip(
        json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": "msg-1", "delta": "Hello, world."}),
    );
    round_trip(json!({"type": "TEXT_MESSAGE_END", "messageId": "msg-1"}));
}

#[test]
fn tool_call_example_from_the_ag_ui_docs_round_trips() {
    let start = round_trip(json!({
        "type": "TOOL_CALL_START", "toolCallId": "call-1",
        "toolCallName": "search", "parentMessageId": "msg-1"
    }));
    assert_eq!(
        start,
        AguiEvent::ToolCallStart {
            tool_call_id: "call-1".to_owned(),
            tool_call_name: "search".to_owned(),
            parent_message_id: Some("msg-1".to_owned())
        }
    );
    round_trip(json!({"type": "TOOL_CALL_ARGS", "toolCallId": "call-1", "delta": "{\"q\":"}));
    round_trip(json!({"type": "TOOL_CALL_END", "toolCallId": "call-1"}));
}

#[test]
fn run_events_use_the_schema_field_names() {
    round_trip(json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r"}));
    let finished = round_trip(json!({
        "type": "RUN_FINISHED", "threadId": "t", "runId": "r",
        "outcome": {"type": "cancelled"},
        "usage": [{"inputTokens": 1, "outputTokens": 2, "totalTokens": 3}]
    }));
    assert_eq!(
        finished,
        AguiEvent::RunFinished {
            thread_id: "t".to_owned(),
            run_id: "r".to_owned(),
            outcome: Some(RunOutcome::Cancelled),
            usage: Some(vec![TokenUsage::new(1, 2)])
        }
    );
    round_trip(
        json!({"type": "RUN_FINISHED", "threadId": "t", "runId": "r", "outcome": {"type": "success"}}),
    );
    round_trip(json!({"type": "RUN_FINISHED", "threadId": "t", "runId": "r"}));
    round_trip(json!({"type": "RUN_ERROR", "message": "boom", "code": "mid_error"}));
    round_trip(json!({"type": "RUN_ERROR", "message": "boom"}));
}

#[test]
fn optional_fields_are_left_out_when_absent() {
    let event = AguiEvent::ToolCallStart {
        tool_call_id: "c".to_owned(),
        tool_call_name: "n".to_owned(),
        parent_message_id: None,
    };
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({"type": "TOOL_CALL_START", "toolCallId": "c", "toolCallName": "n"})
    );
    assert_eq!(
        serde_json::to_value(TokenUsage::default()).unwrap(),
        json!({})
    );
}

#[test]
fn every_variant_passes_the_stream_field_check() {
    let stream = vec![
        json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r"}),
        json!({"type": "TEXT_MESSAGE_START", "messageId": "m", "role": "assistant"}),
        json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": "m", "delta": "x"}),
        json!({"type": "TOOL_CALL_START", "toolCallId": "c", "toolCallName": "n", "parentMessageId": "m"}),
        json!({"type": "TOOL_CALL_ARGS", "toolCallId": "c", "delta": "{}"}),
        json!({"type": "TOOL_CALL_END", "toolCallId": "c"}),
        json!({"type": "TEXT_MESSAGE_END", "messageId": "m"}),
        json!({"type": "RUN_FINISHED", "threadId": "t", "runId": "r", "outcome": {"type": "success"}}),
        json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r2"}),
        json!({"type": "RUN_ERROR", "message": "boom", "code": "mid_error"}),
    ];
    for doc in &stream {
        round_trip(doc.clone());
    }
    assert_valid_stream(&stream);
}

#[test]
fn an_unknown_outcome_is_rejected() {
    let doc = json!({"type": "RUN_FINISHED", "threadId": "t", "runId": "r", "outcome": {"type": "interrupt", "interrupts": []}});
    assert!(serde_json::from_value::<AguiEvent>(doc).is_err());
}
