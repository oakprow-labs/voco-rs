//! Earlier turns that arrive as input, before the text to answer.
mod common;

use common::history::*;
use common::prefix::{json_string, split_at_user_text};
use common::spec::*;
use common::*;
use serde_json::{Value, json};
use voco_core::{Event, HistoryEntry, MidInput, TextKind, TurnId};

const PARTIAL: &str = "what time";

#[tokio::test]
async fn the_second_request_carries_the_first_turn_and_no_empty_tools() {
    let first = vec![final_text(0, "hi").kind];
    let second = vec![history(hello()), question()];
    let bodies = bodies(config().system("Be brief."), [first, second]).await;
    assert_eq!(
        bodies,
        [
            concat!(
                r#"{"messages":[{"content":"Be brief.","role":"system"},"#,
                r#"{"content":"hi","role":"user"}],"#,
                r#""model":"test-model","stream":true,"stream_options":{"include_usage":true}}"#
            ),
            concat!(
                r#"{"model":"test-model","stream":true,"stream_options":{"include_usage":true},"#,
                r#""messages":[{"role":"system","content":"Be brief."},"#,
                r#"{"role":"user","content":"hi"},"#,
                r#"{"role":"assistant","content":"hello"},"#,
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
    let tool = json!({"type": "function", "function": {"name": "clock"}});
    let config = config()
        .system("Be brief.")
        .tools([tool.clone()])
        .history([HistoryEntry::user("a"), HistoryEntry::agent("b")]);
    let inputs = vec![history(hello()), question()];
    let expected = pairs(&[
        ("system", "Be brief."),
        ("user", "a"),
        ("assistant", "b"),
        ("user", "hi"),
        ("assistant", "hello"),
        ("user", QUESTION),
    ]);
    assert_eq!(messages(config.clone(), inputs.clone()).await, expected);
    let body: Value = serde_json::from_str(&body(config, inputs).await).expect("json");
    assert_eq!(body["tools"], json!([tool]));
}

#[tokio::test]
async fn a_config_with_history_and_no_tools_sends_no_tools_key() {
    let body: Value =
        serde_json::from_str(&body(config().history(hello()), vec![question()]).await)
            .expect("json");
    assert_eq!(body.get("tools"), None);
    assert_eq!(body["messages"].as_array().expect("array").len(), 3);
}

#[tokio::test]
async fn neighbours_of_one_role_are_joined_also_with_the_text_to_answer() {
    let user = HistoryEntry::user;
    let cases = [
        // A turn whose reply failed, just before this one.
        (
            vec![user("hi"), HistoryEntry::agent("hello"), user("so")],
            vec![
                ("user", "hi"),
                ("assistant", "hello"),
                ("user", "so\nwhat time is it"),
            ],
        ),
        // Two such turns, then one that was answered.
        (
            vec![user("a"), user("b"), user("c"), HistoryEntry::agent("d")],
            vec![("user", "a\nb\nc"), ("assistant", "d"), ("user", QUESTION)],
        ),
        // An entry without text does not keep its neighbours apart.
        (
            vec![user("a"), HistoryEntry::interrupted_agent(""), user("b")],
            vec![("user", "a\nb\nwhat time is it")],
        ),
        (
            vec![
                user("a"),
                HistoryEntry::interrupted_agent("b"),
                HistoryEntry::agent("c"),
            ],
            vec![("user", "a"), ("assistant", "b\nc"), ("user", QUESTION)],
        ),
    ];
    for (entries, expected) in cases {
        let sent = messages(config(), vec![history(entries), question()]).await;
        assert_eq!(sent, pairs(&expected));
    }
}

#[tokio::test]
async fn the_history_of_the_config_is_never_joined() {
    let user = HistoryEntry::user;
    let config = config().history([user("a"), user("b")]);
    let alone = messages(config.clone(), vec![question()]).await;
    assert_eq!(
        alone,
        pairs(&[("user", "a"), ("user", "b"), ("user", QUESTION)])
    );
    let with_input = messages(config, vec![history([user("c")]), question()]).await;
    assert_eq!(
        with_input,
        pairs(&[("user", "a"), ("user", "b"), ("user", "c\nwhat time is it")])
    );
}

#[tokio::test]
async fn a_speculative_request_and_the_final_one_share_everything_before_the_text() {
    let earlier = history(hello());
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
    assert!(prefix.contains("hello"));
    assert_eq!((spec_prefix, spec_tail), (prefix, tail));

    // An unanswered question is joined with the text and still ends where the text begins.
    let earlier = history([HistoryEntry::user("so")]);
    let [spec, fin] = bodies(
        config().can_speculate(true),
        [
            vec![earlier.clone(), speculative(0, PARTIAL).kind],
            vec![earlier, question()],
        ],
    )
    .await;
    let joined = json_string("so\n");
    let prefix = joined.trim_end_matches('"');
    let at = fin.find(prefix).expect("the unanswered question") + prefix.len();
    assert_eq!(spec[..at], fin[..at]);
    assert_eq!(spec[at..], format!("{PARTIAL}\"}}]}}"));
    assert_eq!(fin[at..], format!("{QUESTION}\"}}]}}"));
}

#[tokio::test]
async fn the_last_history_before_the_text_counts() {
    let partial = MidInput::UserText {
        kind: TextKind::Partial,
        text: PARTIAL.into(),
        speculative: false,
    };
    let old = history([HistoryEntry::agent("old")]);
    let sent = messages(config(), vec![old, partial, history(hello()), question()]).await;
    assert_eq!(
        sent,
        pairs(&[("user", "hi"), ("assistant", "hello"), ("user", QUESTION)])
    );
}

#[tokio::test]
async fn a_history_alone_sends_no_request() {
    let server = serve(answer()).await;
    let event = Event::new(TurnId(0), 0, history(hello()));
    // The server would answer a request.
    assert!(run_one(&mid(&server), event).await.is_empty());
}
