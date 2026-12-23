use serde_json::Value;
use voco_core::{CancelToken, Event, History, HistoryEntry, Mid, MidInput, TurnId};
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};

use super::spec::*;
use super::*;

pub fn config() -> OpenAiCompatConfig {
    OpenAiCompatConfig::new("", "test-model")
}

pub fn history(entries: impl IntoIterator<Item = HistoryEntry>) -> MidInput {
    let mut history = History::new();
    entries.into_iter().for_each(|entry| history.push(entry));
    MidInput::History(history)
}

pub fn hello() -> [HistoryEntry; 2] {
    [HistoryEntry::user("hi"), HistoryEntry::agent("hello")]
}

pub fn question() -> MidInput {
    final_text(0, QUESTION).kind
}

/// The bodies one middle sends for these runs, in order.
pub async fn bodies<const N: usize>(
    mut config: OpenAiCompatConfig,
    runs: [Vec<MidInput>; N],
) -> [String; N] {
    let server = serve_each((0..N).map(|_| answer()).collect()).await;
    config.base_url = server.url();
    let mid = OpenAiCompatMid::new(config).expect("build");
    let mut bodies = Vec::new();
    for (turn, inputs) in runs.into_iter().enumerate() {
        let events = inputs.into_iter().zip(0..);
        let events = events.map(|(kind, seq)| Event::new(TurnId(turn as u64), seq, kind));
        let out = drain(mid.run(input(events.collect()), CancelToken::new())).await;
        assert_eq!(texts(&out), ["It is ", "noon."]);
        bodies.push(server.request_nth(turn).await.expect("request").body);
    }
    bodies.try_into().expect("one body per run")
}

pub async fn body(config: OpenAiCompatConfig, inputs: Vec<MidInput>) -> String {
    let [body] = bodies(config, [inputs]).await;
    body
}

/// The role and text of each message.
pub async fn messages(config: OpenAiCompatConfig, inputs: Vec<MidInput>) -> Vec<(String, String)> {
    let body: Value = serde_json::from_str(&body(config, inputs).await).expect("json");
    let field = |message: &Value, name: &str| message[name].as_str().expect("text").to_owned();
    let messages = body["messages"].as_array().expect("array");
    messages
        .iter()
        .map(|message| (field(message, "role"), field(message, "content")))
        .collect()
}

pub fn pairs(messages: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |&(role, text): &(&str, &str)| (role.to_owned(), text.to_owned());
    messages.iter().map(owned).collect()
}
