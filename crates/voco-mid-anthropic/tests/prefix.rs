mod common;

use common::spec::*;
use common::*;
use serde_json::{Value, json};
use voco_core::HistoryEntry;
use voco_mid_anthropic::{AnthropicConfig, AnthropicMid};
use voco_test_sse::FakeServer;

const PARTIAL: &str = "what time";

fn clock() -> Value {
    json!({"name": "clock", "description": "the time", "input_schema": {"type": "object"}})
}

fn weather() -> Value {
    json!({"name": "weather", "description": "the sky", "input_schema": {"type": "object"}})
}

fn config(server: &FakeServer) -> AnthropicConfig {
    AnthropicConfig::new(server.url(), "test-model").can_speculate(true)
}

fn json_string(text: &str) -> String {
    Value::String(text.into()).to_string()
}

async fn bodies(config: AnthropicConfig, texts: [(&str, bool); 2]) -> [String; 2] {
    let server = serve_each(vec![answer(), answer()]).await;
    let config = AnthropicConfig {
        base_url: server.url(),
        ..config
    };
    let mid = AnthropicMid::new(config).expect("build");
    for (turn, (text, speculative_run)) in texts.into_iter().enumerate() {
        let event = if speculative_run {
            speculative(turn as u64, text)
        } else {
            final_text(turn as u64, text)
        };
        run_one(&mid, event).await;
    }
    [
        server.request_nth(0).await.expect("first").body,
        server.request_nth(1).await.expect("second").body,
    ]
}

fn split_at_user_text<'a>(body: &'a str, text: &str) -> (&'a str, &'a str) {
    let needle = json_string(text);
    let at = body.rfind(&needle).expect("user text in body");
    (&body[..at], &body[at + needle.len()..])
}

fn full_config(server: &FakeServer) -> AnthropicConfig {
    config(server)
        .system("Be brief.")
        .tools([clock(), weather()])
        .history([HistoryEntry::user("hi"), HistoryEntry::agent("hello")])
}

#[tokio::test]
async fn no_history_and_no_tools_keeps_todays_body() {
    let server = serve(answer()).await;
    let config = AnthropicConfig::new(server.url(), "test-model").system("Be brief.");
    let mid = AnthropicMid::new(config).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    let body = server.request().await.expect("request").body;
    assert_eq!(
        body,
        r#"{"max_tokens":1024,"messages":[{"content":"what time is it","role":"user"}],"model":"test-model","stream":true,"system":"Be brief."}"#
    );
}

#[tokio::test]
async fn the_request_is_tools_then_system_then_history_then_the_user_text() {
    let server = serve(answer()).await;
    let mid = AnthropicMid::new(full_config(&server)).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    let body = server.request().await.expect("request").body;
    assert_eq!(
        body,
        concat!(
            r#"{"model":"test-model","max_tokens":1024,"stream":true,"#,
            r#""tools":[{"description":"the time","input_schema":{"type":"object"},"name":"clock"},"#,
            r#"{"description":"the sky","input_schema":{"type":"object"},"name":"weather"}],"#,
            r#""system":[{"text":"Be brief.","type":"text"}],"#,
            r#""messages":[{"role":"user","content":"hi"},"#,
            r#"{"role":"assistant","content":[{"cache_control":{"type":"ephemeral"},"text":"hello","type":"text"}]},"#,
            r#"{"role":"user","content":"what time is it"}]}"#
        )
    );
}

#[tokio::test]
async fn a_speculative_and_a_final_request_share_every_byte_before_the_user_text() {
    let server = serve(answer()).await;
    let config = full_config(&server);
    let [spec, fin] = bodies(
        config,
        [(PARTIAL, true), ("what time is it in Paris", false)],
    )
    .await;
    let (spec_prefix, spec_tail) = split_at_user_text(&spec, PARTIAL);
    let (fin_prefix, fin_tail) = split_at_user_text(&fin, "what time is it in Paris");
    assert_eq!(spec_prefix, fin_prefix);
    assert_eq!(spec_tail, fin_tail);
    assert_eq!(spec_tail, "}]}");
    assert!(spec_prefix.ends_with(r#"{"role":"user","content":"#));
}

#[tokio::test]
async fn the_user_text_is_the_last_thing_in_the_body() {
    let server = serve(answer()).await;
    let config = full_config(&server);
    let [spec, fin] = bodies(config, [(QUESTION, true), (QUESTION, false)]).await;
    assert_eq!(spec, fin);
    assert!(fin.ends_with(&format!("{}}}]}}", json_string(QUESTION))));
}

#[tokio::test]
async fn the_breakpoint_sits_on_the_last_block_before_the_user_text() {
    let cases: [(AnthropicConfig, &str); 4] = [
        (
            AnthropicConfig::new("http://x", "m").history([HistoryEntry::user("hi")]),
            "/messages/0/content/0/cache_control",
        ),
        (
            AnthropicConfig::new("http://x", "m")
                .system("S")
                .tools([clock()]),
            "/system/0/cache_control",
        ),
        (
            AnthropicConfig::new("http://x", "m").tools([clock(), weather()]),
            "/tools/1/cache_control",
        ),
        (
            AnthropicConfig::new("http://x", "m")
                .system("S")
                .history([HistoryEntry::agent("a")]),
            "/messages/0/content/0/cache_control",
        ),
    ];
    for (config, pointer) in cases {
        let server = serve(answer()).await;
        let config = AnthropicConfig {
            base_url: server.url(),
            ..config
        };
        let mid = AnthropicMid::new(config).expect("build");
        run_one(&mid, final_text(7, QUESTION)).await;
        let body = server.request().await.expect("request").body;
        let value: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(
            value.pointer(pointer),
            Some(&json!({"type": "ephemeral"})),
            "{pointer}"
        );
        assert_eq!(body.matches("cache_control").count(), 1, "{pointer}");
    }
}

#[tokio::test]
async fn empty_history_with_tools_sends_only_the_user_message() {
    let server = serve(answer()).await;
    let config = config(&server).tools([clock()]).history(Vec::new());
    let mid = AnthropicMid::new(config).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    let value: Value = serde_json::from_str(&server.request().await.expect("req").body).expect("json");
    assert_eq!(
        value["messages"],
        json!([{"role": "user", "content": QUESTION}])
    );
    assert_eq!(value["tools"], json!([{
        "name": "clock", "description": "the time", "input_schema": {"type": "object"},
        "cache_control": {"type": "ephemeral"}
    }]));
}

#[tokio::test]
async fn history_ending_with_an_agent_turn_precedes_the_user_text() {
    let server = serve(answer()).await;
    let config = config(&server).history([
        HistoryEntry::user("hi"),
        HistoryEntry::agent("hello"),
        HistoryEntry::interrupted_agent("how can"),
    ]);
    let mid = AnthropicMid::new(config).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    let value: Value = serde_json::from_str(&server.request().await.expect("req").body).expect("json");
    let roles: Vec<&str> = value["messages"]
        .as_array()
        .expect("array")
        .iter()
        .map(|m| m["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, ["user", "assistant", "assistant", "user"]);
    assert_eq!(
        value["messages"][2]["content"][0]["text"],
        json!("how can")
    );
    assert_eq!(value["messages"][3]["content"], json!(QUESTION));
}

#[tokio::test]
async fn history_entries_without_text_are_left_out() {
    let server = serve(answer()).await;
    let config = config(&server).history([HistoryEntry::user("hi"), HistoryEntry::agent("")]);
    let mid = AnthropicMid::new(config).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    let value: Value = serde_json::from_str(&server.request().await.expect("req").body).expect("json");
    assert_eq!(value["messages"].as_array().expect("array").len(), 2);
}

#[tokio::test]
async fn many_tools_keep_the_order_given_and_a_reordered_list_is_not_sorted() {
    let tools: Vec<Value> = (0..40)
        .map(|n| json!({"name": format!("tool_{:02}", 39 - n), "input_schema": {}}))
        .collect();
    let mut reversed = tools.clone();
    reversed.reverse();
    let mut seen = Vec::new();
    for list in [tools.clone(), reversed] {
        let server = serve(answer()).await;
        let mid = AnthropicMid::new(config(&server).tools(list.clone())).expect("build");
        run_one(&mid, final_text(7, QUESTION)).await;
        let value: Value =
            serde_json::from_str(&server.request().await.expect("req").body).expect("json");
        let names: Vec<String> = value["tools"]
            .as_array()
            .expect("array")
            .iter()
            .map(|t| t["name"].as_str().expect("name").to_owned())
            .collect();
        let given: Vec<String> = list
            .iter()
            .map(|t| t["name"].as_str().expect("name").to_owned())
            .collect();
        assert_eq!(names, given);
        seen.push(names);
    }
    assert_ne!(seen[0], seen[1]);
}

#[tokio::test]
async fn history_and_tools_options_have_defaults_and_setters() {
    let config = AnthropicConfig::new("http://x", "m");
    assert!(config.history.is_empty() && config.tools.is_empty());
    let config = config.tools([clock()]).history([HistoryEntry::user("a")]);
    assert_eq!(config.tools, vec![clock()]);
    assert_eq!(config.history, vec![HistoryEntry::user("a")]);
}
