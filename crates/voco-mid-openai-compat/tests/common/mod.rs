#![allow(dead_code, clippy::expect_used)]

pub mod history;
pub mod prefix;
pub mod spec;

use std::time::Duration;

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;
use voco_core::{CancelToken, Error, Event, Mid, MidInput, MidOutput, TextKind, TurnId, Usage};
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};
use voco_test_sse::{FakeServer, Script, Step};

pub type Out = Result<Event<MidOutput>, Error>;

pub fn mid(server: &FakeServer) -> OpenAiCompatMid {
    let config = OpenAiCompatConfig::new(format!("{}/v1", server.url()), "test-model");
    OpenAiCompatMid::new(config).expect("build")
}

pub fn mid_with_cap(server: &FakeServer, cap: usize) -> OpenAiCompatMid {
    OpenAiCompatMid::new(OpenAiCompatConfig::new(server.url(), "test-model").max_event_bytes(cap))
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

pub fn chunk(content: &str) -> Step {
    Step::send(&format!(
        "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":{}}}}}]}}\n\n",
        serde_json::to_string(content).expect("json")
    ))
}

pub fn done() -> Step {
    Step::send("data: [DONE]\n\n")
}

pub async fn collect(mid: &OpenAiCompatMid, text: &str) -> Vec<Out> {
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

pub fn spawn_run(mid: OpenAiCompatMid, events: Vec<Event<MidInput>>) -> Running {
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
