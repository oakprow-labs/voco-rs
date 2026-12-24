use serde_json::Value;
use voco_core::{CancelToken, Event, History, HistoryEntry, Mid, MidInput, TurnId};
use voco_mid_anthropic::{AnthropicConfig, AnthropicMid};

use super::spec::*;
use super::*;

pub fn config() -> AnthropicConfig {
    AnthropicConfig::new("", "test-model")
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
    mut config: AnthropicConfig,
    runs: [Vec<MidInput>; N],
) -> [String; N] {
    let server = serve_each((0..N).map(|_| answer()).collect()).await;
    config.base_url = server.url();
    let mid = AnthropicMid::new(config).expect("build");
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

pub async fn body(config: AnthropicConfig, inputs: Vec<MidInput>) -> Value {
    let [body] = bodies(config, [inputs]).await;
    assert_eq!(body.matches("cache_control").count(), 1, "{body}");
    serde_json::from_str(&body).expect("json")
}
