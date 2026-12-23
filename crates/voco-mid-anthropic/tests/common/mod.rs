#![allow(dead_code, clippy::expect_used)]

pub mod history;
pub mod prefix;
pub mod spec;

use std::time::Duration;

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;
use voco_core::{CancelToken, Error, Event, Mid, MidInput, MidOutput, TextKind, TurnId, Usage};
use voco_mid_anthropic::{AnthropicConfig, AnthropicMid};
use voco_test_sse::{FakeServer, Script, Step};

pub type Out = Result<Event<MidOutput>, Error>;

pub fn mid(server: &FakeServer) -> AnthropicMid {
    let config = AnthropicConfig::new(server.url(), "test-model");
    AnthropicMid::new(config).expect("build")
}

pub fn mid_with_cap(server: &FakeServer, cap: usize) -> AnthropicMid {
    AnthropicMid::new(AnthropicConfig::new(server.url(), "test-model").max_event_bytes(cap))
        .expect("build")
}

pub fn user_text(text: &str) -> Event<MidInput> {
    Event::new(
        TurnId(7),
        0,
        MidInput::UserText {
            kind: TextKind::Final,
            text: text.into(),
            speculative: false,
        },
    )
}

pub fn input(events: Vec<Event<MidInput>>) -> BoxStream<'static, Event<MidInput>> {
    futures::stream::iter(events).boxed()
}

pub async fn serve(steps: Vec<Step>) -> FakeServer {
    FakeServer::start(Script::sse(steps)).await.expect("server")
}

pub fn event(name: &str, data: &str) -> Step {
    Step::send(&format!("event: {name}\ndata: {data}\n\n"))
}

pub fn start(input_tokens: u64) -> Step {
    event(
        "message_start",
        &format!(
            "{{\"type\":\"message_start\",\"message\":{{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"usage\":{{\"input_tokens\":{input_tokens},\"output_tokens\":1}}}}}}"
        ),
    )
}

pub fn block_start() -> Step {
    event(
        "content_block_start",
        "{\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}",
    )
}

pub fn chunk(content: &str) -> Step {
    event(
        "content_block_delta",
        &format!(
            "{{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"text_delta\",\"text\":{}}}}}",
            serde_json::to_string(content).expect("json")
        ),
    )
}

pub fn msg_delta(output_tokens: u64) -> Step {
    event(
        "message_delta",
        &format!(
            "{{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"end_turn\",\"stop_sequence\":null}},\"usage\":{{\"output_tokens\":{output_tokens}}}}}"
        ),
    )
}

pub fn done() -> Step {
    event("message_stop", "{\"type\":\"message_stop\"}")
}

pub fn ping() -> Step {
    event("ping", "{\"type\": \"ping\"}")
}

pub fn one_frame(steps: Vec<Step>) -> Step {
    let mut bytes = Vec::new();
    for step in steps {
        if let Step::Send(part) = step {
            bytes.extend(part);
        }
    }
    Step::Send(bytes)
}

/// A full well-formed reply: start, block start, the deltas, block stop, message delta, stop.
pub fn reply(deltas: &[&str], input_tokens: u64, output_tokens: u64) -> Vec<Step> {
    let mut steps = vec![start(input_tokens), block_start(), ping()];
    steps.extend(deltas.iter().map(|d| chunk(d)));
    steps.push(event(
        "content_block_stop",
        "{\"type\":\"content_block_stop\",\"index\":0}",
    ));
    steps.push(msg_delta(output_tokens));
    steps.push(done());
    steps
}

pub async fn collect(mid: &AnthropicMid, text: &str) -> Vec<Out> {
    let stream = mid.run(input(vec![user_text(text)]), CancelToken::new());
    tokio::time::timeout(Duration::from_secs(5), stream.collect())
        .await
        .expect("stream did not end")
}

pub fn texts(out: &[Out]) -> Vec<String> {
    out.iter()
        .filter_map(|e| match e {
            Ok(Event {
                kind: MidOutput::TextDelta { text },
                ..
            }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub fn usage_of(out: &[Out]) -> Option<Usage> {
    out.iter().find_map(|e| match e {
        Ok(Event {
            kind: MidOutput::Done { usage },
            ..
        }) => Some(*usage),
        _ => None,
    })
}

pub fn error_count(out: &[Out]) -> usize {
    out.iter()
        .filter(|e| {
            matches!(
                e,
                Ok(Event {
                    kind: MidOutput::Error { .. },
                    ..
                })
            )
        })
        .count()
}

pub struct Running {
    pub cancel: CancelToken,
    pub rx: mpsc::UnboundedReceiver<Out>,
}

pub fn spawn_run(mid: AnthropicMid, events: Vec<Event<MidInput>>) -> Running {
    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::unbounded_channel();
    let stream = mid.run(input(events), cancel.clone());
    tokio::spawn(async move {
        let _keep = mid;
        let mut stream = stream;
        while let Some(item) = stream.next().await {
            if tx.send(item).is_err() {
                break;
            }
        }
    });
    Running { cancel, rx }
}

impl Running {
    pub async fn next(&mut self) -> Option<Out> {
        tokio::time::timeout(Duration::from_secs(5), self.rx.recv())
            .await
            .expect("timed out waiting for the stream")
    }
}
