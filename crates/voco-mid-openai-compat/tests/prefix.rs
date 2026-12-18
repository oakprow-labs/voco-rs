mod common;

use common::spec::*;
use common::*;
use serde_json::{Value, json};
use voco_core::HistoryEntry;
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};

const PARTIAL: &str = "what time";
const PARIS: &str = "what time is it in Paris";

fn clock() -> Value {
    json!({"type": "function", "function": {"name": "clock", "parameters": {"type": "object"}}})
}

fn weather() -> Value {
    json!({"type": "function", "function": {"name": "weather", "parameters": {"type": "object"}}})
}

fn json_string(text: &str) -> String {
    Value::String(text.into()).to_string()
}

fn full_config() -> OpenAiCompatConfig {
    OpenAiCompatConfig::new("http://x", "test-model")
        .can_speculate(true)
        .system("Be brief.")
        .tools([clock(), weather()])
        .history([HistoryEntry::user("hi"), HistoryEntry::agent("hello")])
}

async fn bodies(config: OpenAiCompatConfig, texts: [(&str, bool); 2]) -> [String; 2] {
    let server = serve_each(vec![answer(), answer()]).await;
    let config = OpenAiCompatConfig {
        base_url: format!("{}/v1", server.url()),
        ..config
    };
    let mid = OpenAiCompatMid::new(config).expect("build");
    for (turn, (text, is_speculative)) in texts.into_iter().enumerate() {
        let event = if is_speculative {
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

async fn body_of(config: OpenAiCompatConfig) -> String {
    let server = serve(answer()).await;
    let config = OpenAiCompatConfig {
        base_url: format!("{}/v1", server.url()),
        ..config
    };
    let mid = OpenAiCompatMid::new(config).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    server.request().await.expect("request").body
}

fn split_at_user_text<'a>(body: &'a str, text: &str) -> (&'a str, &'a str) {
    let needle = json_string(text);
    let at = body.rfind(&needle).expect("user text in body");
    (&body[..at], &body[at + needle.len()..])
}

#[tokio::test]
async fn no_history_and_no_tools_keeps_todays_body() {
    let body = body_of(OpenAiCompatConfig::new("", "test-model").system("Be brief.")).await;
    assert_eq!(
        body,
        r#"{"messages":[{"content":"Be brief.","role":"system"},{"content":"what time is it","role":"user"}],"model":"test-model","stream":true,"stream_options":{"include_usage":true}}"#
    );
}

#[tokio::test]
async fn the_request_is_tools_then_system_then_history_then_the_user_text() {
    let body = body_of(full_config()).await;
    assert_eq!(
        body,
        concat!(
            r#"{"model":"test-model","stream":true,"stream_options":{"include_usage":true},"#,
            r#""tools":[{"function":{"name":"clock","parameters":{"type":"object"}},"type":"function"},"#,
            r#"{"function":{"name":"weather","parameters":{"type":"object"}},"type":"function"}],"#,
            r#""messages":[{"role":"system","content":"Be brief."},"#,
            r#"{"role":"user","content":"hi"},"#,
            r#"{"role":"assistant","content":"hello"},"#,
            r#"{"role":"user","content":"what time is it"}]}"#
        )
    );
}

#[tokio::test]
async fn a_speculative_and_a_final_request_share_every_byte_before_the_user_text() {
    let [spec, fin] = bodies(full_config(), [(PARTIAL, true), (PARIS, false)]).await;
    let (spec_prefix, spec_tail) = split_at_user_text(&spec, PARTIAL);
    let (fin_prefix, fin_tail) = split_at_user_text(&fin, PARIS);
    assert_eq!(spec_prefix, fin_prefix);
    assert_eq!(spec_tail, "}]}");
    assert_eq!(fin_tail, "}]}");
    assert!(spec_prefix.ends_with(r#"{"role":"user","content":"#));
}

#[tokio::test]
async fn the_user_text_is_the_last_thing_in_the_body() {
    let [spec, fin] = bodies(full_config(), [(QUESTION, true), (QUESTION, false)]).await;
    assert_eq!(spec, fin);
    assert!(fin.ends_with(&format!("{}}}]}}", json_string(QUESTION))));
}

#[tokio::test]
async fn no_cache_breakpoint_is_sent() {
    assert!(!body_of(full_config()).await.contains("cache_control"));
}

#[tokio::test]
async fn empty_history_with_tools_sends_the_tools_and_only_the_user_message() {
    let body = body_of(OpenAiCompatConfig::new("", "m").tools([clock()]).history(Vec::new())).await;
    let value: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(
        value["messages"],
        json!([{"role": "user", "content": QUESTION}])
    );
    assert_eq!(value["tools"], json!([clock()]));
    assert!(body.find("\"tools\"") < body.find("\"messages\""));
}

#[tokio::test]
async fn history_ending_with_an_agent_turn_precedes_the_user_text() {
    let config = OpenAiCompatConfig::new("", "m").history([
        HistoryEntry::user("hi"),
        HistoryEntry::agent("hello"),
        HistoryEntry::interrupted_agent("how can"),
    ]);
    let value: Value = serde_json::from_str(&body_of(config).await).expect("json");
    let roles: Vec<&str> = value["messages"]
        .as_array()
        .expect("array")
        .iter()
        .map(|m| m["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, ["user", "assistant", "assistant", "user"]);
    assert_eq!(value["messages"][2]["content"], json!("how can"));
}

#[tokio::test]
async fn history_entries_without_text_are_left_out() {
    let config = OpenAiCompatConfig::new("", "m")
        .history([HistoryEntry::user("hi"), HistoryEntry::agent("")]);
    let value: Value = serde_json::from_str(&body_of(config).await).expect("json");
    assert_eq!(value["messages"].as_array().expect("array").len(), 2);
}

#[tokio::test]
async fn many_tools_keep_the_order_given_and_a_reordered_list_is_not_sorted() {
    let tools: Vec<Value> = (0..40)
        .map(|n| json!({"type": "function", "function": {"name": format!("tool_{:02}", 39 - n)}}))
        .collect();
    let mut reversed = tools.clone();
    reversed.reverse();
    let mut seen = Vec::new();
    for list in [tools, reversed] {
        let config = OpenAiCompatConfig::new("", "m").tools(list.clone());
        let value: Value = serde_json::from_str(&body_of(config).await).expect("json");
        assert_eq!(value["tools"], Value::Array(list));
        seen.push(value["tools"].to_string());
    }
    assert_ne!(seen[0], seen[1]);
}

#[tokio::test]
async fn history_and_tools_options_have_defaults_and_setters() {
    let config = OpenAiCompatConfig::new("http://x", "m");
    assert!(config.history.is_empty() && config.tools.is_empty());
    let config = config.tools([clock()]).history([HistoryEntry::user("a")]);
    assert_eq!(config.tools, vec![clock()]);
    assert_eq!(config.history, vec![HistoryEntry::user("a")]);
}
