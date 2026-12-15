#![allow(dead_code, clippy::unwrap_used, clippy::panic)]

use std::collections::HashSet;

use serde_json::Value;
use voco_agui::AguiEvent;
use voco_core::{Event, MidOutput, SttEvent, ToolCall, TtsOutput, TurnId, Usage};

pub fn text(turn: u64, seq: u64, text: &str) -> Event<MidOutput> {
    Event::new(
        TurnId(turn),
        seq,
        MidOutput::TextDelta {
            text: text.to_owned(),
        },
    )
}

pub fn mid_done(turn: u64, seq: u64, usage: Usage) -> Event<MidOutput> {
    Event::new(TurnId(turn), seq, MidOutput::Done { usage })
}

pub fn mid_error(turn: u64, seq: u64, message: &str) -> Event<MidOutput> {
    Event::new(
        TurnId(turn),
        seq,
        MidOutput::Error {
            message: message.to_owned(),
        },
    )
}

pub fn tool_call(turn: u64, seq: u64, id: &str, name: &str, arguments: &str) -> Event<MidOutput> {
    Event::new(
        TurnId(turn),
        seq,
        MidOutput::ToolCall(ToolCall::new(
            id.to_owned(),
            name.to_owned(),
            arguments.to_owned(),
        )),
    )
}

pub fn audio(turn: u64, seq: u64, range: std::ops::Range<usize>) -> Event<TtsOutput> {
    Event::new(
        TurnId(turn),
        seq,
        TtsOutput::Audio {
            frame: voco_core::AudioFrame::new(vec![0.0; 160], 16_000),
            covers_text_range: range,
        },
    )
}

pub fn tts_done(turn: u64, seq: u64) -> Event<TtsOutput> {
    Event::new(TurnId(turn), seq, TtsOutput::Done)
}

pub fn stt_final(turn: u64, seq: u64, text: &str) -> Event<SttEvent> {
    Event::new(
        TurnId(turn),
        seq,
        SttEvent::Final {
            text: text.to_owned(),
            start_ms: 0,
            end_ms: 500,
        },
    )
}

pub fn stt_partial(turn: u64, seq: u64, text: &str) -> Event<SttEvent> {
    Event::new(
        TurnId(turn),
        seq,
        SttEvent::Partial {
            text: text.to_owned(),
            stable_prefix_len: 0,
        },
    )
}

pub fn json(events: &[AguiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap())
        .collect()
}

pub fn round_trip(doc: Value) -> AguiEvent {
    let event: AguiEvent = serde_json::from_value(doc.clone()).unwrap();
    assert_eq!(serde_json::to_value(&event).unwrap(), doc);
    event
}

pub fn types(events: &[AguiEvent]) -> Vec<String> {
    json(events)
        .iter()
        .map(|event| event["type"].as_str().unwrap().to_owned())
        .collect()
}

fn fields(event_type: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match event_type {
        "RUN_STARTED" => (&["threadId", "runId"], &["parentRunId", "input"]),
        "RUN_FINISHED" => (&["threadId", "runId"], &["result", "outcome", "usage"]),
        "RUN_ERROR" => (&["message"], &["code", "usage"]),
        "TEXT_MESSAGE_START" => (&["messageId"], &["role", "name"]),
        "TEXT_MESSAGE_CONTENT" => (&["messageId", "delta"], &[]),
        "TEXT_MESSAGE_END" => (&["messageId"], &[]),
        "TOOL_CALL_START" => (&["toolCallId", "toolCallName"], &["parentMessageId"]),
        "TOOL_CALL_ARGS" => (&["toolCallId", "delta"], &[]),
        "TOOL_CALL_END" => (&["toolCallId"], &[]),
        "CUSTOM" => (&["name", "value"], &[]),
        other => panic!("{other} is not an AG-UI event type voco emits"),
    }
}

fn check_fields(event: &Value) {
    let object = event.as_object().unwrap();
    let event_type = object["type"].as_str().unwrap();
    let (required, optional) = fields(event_type);
    for name in required {
        assert!(object.contains_key(*name), "{event_type} lacks {name}");
    }
    for name in object.keys() {
        assert!(
            name == "type"
                || name == "timestamp"
                || name == "metadata"
                || required.contains(&name.as_str())
                || optional.contains(&name.as_str()),
            "{event_type} has a field AG-UI does not describe: {name}"
        );
    }
    for name in [
        "threadId",
        "runId",
        "messageId",
        "delta",
        "toolCallId",
        "name",
    ] {
        if let Some(value) = object.get(name) {
            assert!(value.is_string(), "{event_type}.{name} is not a string");
        }
    }
    if let Some(role) = object.get("role") {
        assert!(
            ["developer", "system", "assistant", "user"].contains(&role.as_str().unwrap()),
            "role {role}"
        );
    }
    if let Some(outcome) = object.get("outcome") {
        let kind = outcome["type"].as_str().unwrap();
        assert!(kind == "success" || kind == "cancelled", "outcome {kind}");
        assert_eq!(outcome.as_object().unwrap().len(), 1, "outcome {outcome}");
    }
    if let Some(usage) = object.get("usage") {
        for entry in usage.as_array().unwrap() {
            for (name, value) in entry.as_object().unwrap() {
                assert!(
                    ["inputTokens", "outputTokens", "totalTokens"].contains(&name.as_str()),
                    "usage field {name}"
                );
                assert!(value.is_u64(), "usage {name} = {value}");
            }
        }
    }
}

#[derive(PartialEq)]
enum Run {
    None,
    Active,
    Finished,
    Failed,
}

pub fn assert_valid_stream(events: &[Value]) {
    let mut run = Run::None;
    let mut run_ids = HashSet::new();
    let mut open_messages = HashSet::new();
    let mut open_calls = HashSet::new();
    for (index, event) in events.iter().enumerate() {
        check_fields(event);
        let event_type = event["type"].as_str().unwrap();
        let at = format!("event {index} ({event_type})");
        match event_type {
            "RUN_STARTED" => {
                assert!(run != Run::Active, "{at}: a run is still active");
                assert!(
                    run_ids.insert(event["runId"].as_str().unwrap().to_owned()),
                    "{at}: run id reused"
                );
                run = Run::Active;
            }
            "RUN_FINISHED" => {
                assert!(run == Run::Active, "{at}: no active run");
                assert!(open_messages.is_empty(), "{at}: open messages");
                assert!(open_calls.is_empty(), "{at}: open tool calls");
                run = Run::Finished;
            }
            "RUN_ERROR" => {
                assert!(run != Run::Failed, "{at}: run already failed");
                open_messages.clear();
                open_calls.clear();
                run = Run::Failed;
            }
            _ => {
                assert!(run == Run::Active, "{at}: outside an active run");
                match event_type {
                    "TEXT_MESSAGE_START" => {
                        let id = event["messageId"].as_str().unwrap().to_owned();
                        assert!(open_messages.insert(id), "{at}: message already open");
                    }
                    "TEXT_MESSAGE_CONTENT" => {
                        let id = event["messageId"].as_str().unwrap();
                        assert!(open_messages.contains(id), "{at}: message not open");
                        assert!(
                            !event["delta"].as_str().unwrap().is_empty(),
                            "{at}: empty delta"
                        );
                    }
                    "TEXT_MESSAGE_END" => {
                        let id = event["messageId"].as_str().unwrap();
                        assert!(open_messages.remove(id), "{at}: message not open");
                    }
                    "TOOL_CALL_START" => {
                        let id = event["toolCallId"].as_str().unwrap().to_owned();
                        assert!(open_calls.insert(id), "{at}: tool call already open");
                    }
                    "TOOL_CALL_ARGS" => {
                        let id = event["toolCallId"].as_str().unwrap();
                        assert!(open_calls.contains(id), "{at}: tool call not open");
                    }
                    "TOOL_CALL_END" => {
                        let id = event["toolCallId"].as_str().unwrap();
                        assert!(open_calls.remove(id), "{at}: tool call not open");
                    }
                    _ => {}
                }
            }
        }
    }
}
