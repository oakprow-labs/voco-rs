//! An answer with an error status is reported even if its body never ends.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::*;
use futures::StreamExt;
use tokio::time::timeout;
use voco_core::{CancelToken, Event, Mid, MidOutput};
use voco_test_sse::{FakeServer, Script, Step};

async fn refuse(status: u16, steps: Vec<Step>) -> FakeServer {
    let mut script = Script::status(status, "");
    script.steps = steps;
    FakeServer::start(script).await.expect("server")
}

fn only_error(out: &[Out]) -> &str {
    match out {
        [
            Ok(Event {
                kind: MidOutput::Error { message },
                ..
            }),
        ] => message,
        other => panic!("expected one error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_status_whose_body_stops_is_reported_with_what_came() {
    let server = refuse(401, vec![Step::send("no such key"), Step::WaitForClose]).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(only_error(&out), "HTTP 401: no such key");
    assert!(server.closed_at().await.is_some());
}

#[tokio::test]
async fn a_status_whose_body_drips_is_reported_with_what_came() {
    let drip = (0..200).flat_map(|_| [Step::send("x"), Step::wait_ms(50)]);
    let server = refuse(429, drip.collect()).await;
    let out = collect(&mid(&server), "hi").await;
    let body = only_error(&out).strip_prefix("HTTP 429: ").expect("status");
    assert!(body.starts_with("xx"), "{body}");
    assert!(body.bytes().all(|b| b == b'x'), "{body}");
    assert!(server.closed_at().await.is_some());
}

#[tokio::test]
async fn a_cancel_ends_the_wait_for_the_body() {
    let server = refuse(401, vec![Step::send("no"), Step::WaitForClose]).await;
    let cancel = CancelToken::new();
    let mut run = mid(&server).run(input(vec![user_text("hi")]), cancel.clone());
    let early = timeout(Duration::from_millis(200), run.next()).await;
    assert!(early.is_err(), "{early:?}");
    cancel.cancel();
    let after = timeout(Duration::from_millis(500), run.next()).await;
    assert_eq!(after.expect("still waiting"), None);
}
