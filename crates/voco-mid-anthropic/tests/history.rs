//! Earlier turns that arrive as input, before the text to answer.
mod common;

use common::history::*;
use common::prefix::split_at_user_text;
use common::spec::*;
use common::*;
use serde_json::{Value, json};
use voco_core::{Event, HistoryEntry, MidInput, TextKind, TurnId};

const PARTIAL: &str = "what time";

/// A message whose text is the last block before the user's text.
fn marked(role: &str, text: &str) -> Value {
    let block = json!({"type": "text", "text": text, "cache_control": {"type": "ephemeral"}});
    json!({"role": role, "content": [block]})
}

fn plain(role: &str, text: &str) -> Value {
    json!({"role": role, "content": text})
}

#[tokio::test]
async fn the_second_request_carries_the_first_turn_and_no_empty_tools() {
    let first = vec![final_text(0, "hi").kind];
    let second = vec![history(hello()), question()];
    let bodies = bodies(config().system("Be brief."), [first, second]).await;
    assert_eq!(
        bodies,
        [
            concat!(
                r#"{"max_tokens":1024,"messages":[{"content":"hi","role":"user"}],"#,
                r#""model":"test-model","stream":true,"system":"Be brief."}"#
            ),
            concat!(
                r#"{"model":"test-model","max_tokens":1024,"stream":true,"#,
                r#""system":[{"text":"Be brief.","type":"text"}],"#,
                r#""messages":[{"role":"user","content":"hi"},"#,
                r#"{"role":"assistant","content":[{"cache_control":{"type":"ephemeral"},"text":"hello","type":"text"}]},"#,
                r#"{"role":"user","content":"what time is it"}]}"#
            ),
        ]
    );
}

#[tokio::test]
async fn a_history_without_text_leaves_the_body_as_it_is_without_one() {
    let [none, empty, silent] = bodies(
        config().system("Be brief."),
        [
            vec![question()],
            vec![history([]), question()],
            vec![history([HistoryEntry::interrupted_agent("")]), question()],
        ],
    )
    .await;
    assert_eq!(empty, none);
    assert_eq!(silent, none);
}

#[tokio::test]
async fn the_history_of_the_config_comes_first_and_the_tools_stay() {
    let tool = json!({"name": "clock", "input_schema": {"type": "object"}});
    let config = config()
        .system("Be brief.")
        .tools([tool.clone()])
        .history([HistoryEntry::user("a"), HistoryEntry::agent("b")]);
    let body = body(config, vec![history(hello()), question()]).await;
    assert_eq!(
        body["messages"],
        json!([
            plain("user", "a"),
            plain("assistant", "b"),
            plain("user", "hi"),
            marked("assistant", "hello"),
            plain("user", QUESTION),
        ])
    );
    assert_eq!(body["tools"], json!([tool]));
    assert_eq!(
        body["system"],
        json!([{"type": "text", "text": "Be brief."}])
    );
}

#[tokio::test]
async fn a_config_with_history_and_no_tools_sends_no_tools_key() {
    let body = body(config().history(hello()), vec![question()]).await;
    assert_eq!(body.get("tools"), None);
    assert_eq!(body["messages"].as_array().expect("array").len(), 3);
}

/// The API combines neighbours of one role itself.
#[tokio::test]
async fn neighbours_of_one_role_stay_apart() {
    let entries = [
        HistoryEntry::user("a"),
        HistoryEntry::interrupted_agent(""),
        HistoryEntry::user("b"),
    ];
    let body = body(config(), vec![history(entries), question()]).await;
    assert_eq!(
        body["messages"],
        json!([
            plain("user", "a"),
            marked("user", "b"),
            plain("user", QUESTION)
        ])
    );
}

#[tokio::test]
async fn a_speculative_request_and_the_final_one_share_everything_before_the_text() {
    for entries in [&hello()[..], &hello()[..1]] {
        let earlier = history(entries.to_vec());
        let [spec, fin] = bodies(
            config().can_speculate(true),
            [
                vec![earlier.clone(), speculative(0, PARTIAL).kind],
                vec![earlier, question()],
            ],
        )
        .await;
        let (spec_prefix, spec_tail) = split_at_user_text(&spec, PARTIAL);
        let (prefix, tail) = split_at_user_text(&fin, QUESTION);
        assert!(prefix.contains(r#""hi""#));
        assert_eq!((spec_prefix, spec_tail), (prefix, tail));
    }
}

#[tokio::test]
async fn the_last_history_before_the_text_counts() {
    let partial = MidInput::UserText {
        kind: TextKind::Partial,
        text: PARTIAL.into(),
        speculative: false,
    };
    let old = history([HistoryEntry::agent("old")]);
    let body = body(config(), vec![old, partial, history(hello()), question()]).await;
    assert_eq!(
        body["messages"],
        json!([
            plain("user", "hi"),
            marked("assistant", "hello"),
            plain("user", QUESTION),
        ])
    );
}

#[tokio::test]
async fn a_history_alone_sends_no_request() {
    let server = serve(answer()).await;
    let event = Event::new(TurnId(0), 0, history(hello()));
    // The server would answer a request.
    assert!(run_one(&mid(&server), event).await.is_empty());
}
