mod common;

use std::time::{Duration, Instant};

use common::*;
use futures::SinkExt;
use futures::StreamExt;
use voco_core::{
    CancelTarget, CancelToken, Event, Mid, MidInput, MidOutput, TextKind, TurnId, Usage,
};
use voco_mid_anthropic::{AnthropicConfig, AnthropicMid, DEFAULT_API_VERSION};
use voco_test_sse::{FakeServer, Script, Step};

#[tokio::test]
async fn capabilities_are_text_in_text_out() {
    let server = serve(vec![]).await;
    let caps = mid(&server).capabilities();
    assert!(caps.takes_text && caps.emits_text);
    assert!(!caps.takes_audio && !caps.emits_audio && !caps.can_speculate);
}

#[tokio::test]
async fn request_has_documented_shape() {
    let server = serve(reply(&["a"], 3, 1)).await;
    let config = AnthropicConfig::new(server.url(), "claude-sonnet-5-5")
        .api_key("sk-ant-test")
        .system("be brief")
        .max_tokens(256);
    let mid = AnthropicMid::new(config).expect("build");
    collect(&mid, "hello there").await;

    let req = server.request().await.expect("request");
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/messages");
    assert_eq!(req.header("x-api-key"), Some("sk-ant-test"));
    assert_eq!(req.header("anthropic-version"), Some(DEFAULT_API_VERSION));
    assert!(
        req.header("content-type")
            .is_some_and(|v| v.starts_with("application/json"))
    );
    let body: serde_json::Value = serde_json::from_str(&req.body).expect("json body");
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], 256);
    assert_eq!(body["system"], "be brief");
    assert_eq!(
        body["messages"],
        serde_json::json!([{"role": "user", "content": "hello there"}])
    );
}

#[tokio::test]
async fn api_version_setter_changes_the_header_and_defaults_apply() {
    let server = serve(reply(&["a"], 3, 1)).await;
    let config = AnthropicConfig::new(server.url(), "m").api_version("2099-01-01");
    collect(&AnthropicMid::new(config).expect("build"), "hi").await;
    let req = server.request().await.expect("request");
    assert_eq!(req.header("anthropic-version"), Some("2099-01-01"));
    let body: serde_json::Value = serde_json::from_str(&req.body).expect("json body");
    assert_eq!(body["max_tokens"], voco_mid_anthropic::DEFAULT_MAX_TOKENS);
    assert!(body.get("system").is_none());
}

#[tokio::test]
async fn text_deltas_arrive_in_order_with_monotonic_seq_and_turn_id() {
    let server = serve(reply(&["Hel", "lo", " world"], 3, 4)).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["Hel", "lo", " world"]);
    let seqs: Vec<u64> = out.iter().map(|e| e.as_ref().expect("ok").seq).collect();
    assert_eq!(seqs, [0, 1, 2, 3]);
    assert!(
        out.iter()
            .all(|e| e.as_ref().expect("ok").turn_id == TurnId(7))
    );
}

#[tokio::test]
async fn done_carries_input_tokens_from_start_and_cumulative_output_tokens() {
    let server = serve(reply(&["a", "b"], 25, 15)).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(usage_of(&out), Some(Usage::new(25, 15)));
    assert!(matches!(
        out.last(),
        Some(Ok(Event {
            kind: MidOutput::Done { .. },
            ..
        }))
    ));
}

#[tokio::test]
async fn ping_events_are_ignored_anywhere() {
    let server = serve(vec![
        ping(),
        start(2),
        ping(),
        block_start(),
        chunk("a"),
        ping(),
        chunk("b"),
        msg_delta(2),
        ping(),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a", "b"]);
    assert_eq!(out.len(), 3);
}

#[tokio::test]
async fn message_stop_ends_the_stream_and_later_bytes_are_ignored() {
    let mut steps = reply(&["a"], 1, 1);
    steps.push(chunk("late"));
    let server = serve(steps).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(out.len(), 2);
}

#[tokio::test]
async fn empty_text_delta_emits_no_text_delta() {
    let server = serve(vec![
        start(1),
        block_start(),
        chunk(""),
        chunk("x"),
        msg_delta(1),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["x"]);
    assert_eq!(out.len(), 2);
}

#[tokio::test]
async fn non_text_deltas_are_ignored() {
    let server = serve(vec![
        start(1),
        block_start(),
        event(
            "content_block_delta",
            "{\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"a\\\"\"}}",
        ),
        event(
            "content_block_delta",
            "{\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hmm\"}}",
        ),
        chunk("x"),
        msg_delta(1),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["x"]);
    assert_eq!(error_count(&out), 0);
}

#[tokio::test]
async fn crlf_comments_and_events_split_across_writes_are_handled() {
    let full = "event: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"h\u{e9}llo\"}}\r\n\r\n: comment\r\n\r\nevent: message_stop\r\ndata: {\"type\":\"message_stop\"}\r\n\r\n";
    let bytes = full.as_bytes();
    let cut = full.find('\u{e9}').expect("char") + 1;
    let mut steps = vec![];
    for part in [&bytes[..7], &bytes[7..cut], &bytes[cut..]] {
        steps.push(Step::Send(part.to_vec()));
        steps.push(Step::wait_ms(10));
    }
    let server = serve(steps).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["h\u{e9}llo"]);
    assert_eq!(error_count(&out), 0);
}

#[tokio::test]
async fn malformed_data_line_gives_one_error_and_ends() {
    let server = serve(vec![
        start(1),
        block_start(),
        chunk("a"),
        Step::send("event: content_block_delta\ndata: {not json\n\n"),
        chunk("b"),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(error_count(&out), 1);
    assert_eq!(usage_of(&out), None);
}

#[tokio::test]
async fn error_event_gives_error_with_its_message_and_ends() {
    let server = serve(vec![
        start(1),
        block_start(),
        chunk("a"),
        event(
            "error",
            "{\"type\": \"error\", \"error\": {\"type\": \"overloaded_error\", \"message\": \"Overloaded\"}}",
        ),
        chunk("b"),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a"]);
    match out.last() {
        Some(Ok(Event {
            kind: MidOutput::Error { message },
            ..
        })) => {
            assert!(message.contains("Overloaded"), "{message}");
            assert!(message.contains("overloaded_error"), "{message}");
        }
        other => panic!("expected Error last, got {other:?}"),
    }
    assert_eq!(error_count(&out), 1);
    assert_eq!(usage_of(&out), None);
}

#[tokio::test]
async fn http_error_status_gives_error_event() {
    let server = FakeServer::start(Script::status(
        401,
        "{\"type\":\"error\",\"error\":{\"type\":\"authentication_error\",\"message\":\"invalid x-api-key\"}}",
    ))
    .await
    .expect("server");
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(out.len(), 1);
    match &out[0] {
        Ok(Event {
            kind: MidOutput::Error { message },
            ..
        }) => assert!(message.contains("401"), "{message}"),
        other => panic!("expected Error, got {other:?}"),
    }
}

#[tokio::test]
async fn connection_closed_before_message_stop_gives_error() {
    let server = serve(vec![start(1), block_start(), chunk("a")]).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(error_count(&out), 1);
    assert_eq!(usage_of(&out), None);
}

#[tokio::test]
async fn connection_refused_gives_error_event() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port();
    let config = AnthropicConfig::new(format!("http://127.0.0.1:{port}"), "m");
    let mid = AnthropicMid::new(config).expect("build");
    let out = collect(&mid, "hi").await;
    assert_eq!(error_count(&out), 1);
}

#[tokio::test]
async fn partial_text_makes_no_request() {
    let server = serve(reply(&["a"], 1, 1)).await;
    let mid = mid(&server);
    let partial = Event::new(
        TurnId(7),
        0,
        MidInput::UserText {
            kind: TextKind::Partial,
            text: "he".into(),
            speculative: true,
        },
    );
    let out: Vec<_> = mid
        .run(input(vec![partial]), CancelToken::new())
        .collect()
        .await;
    assert!(out.is_empty());
    assert!(server.request().await.is_none());
}

#[tokio::test]
async fn cancel_mid_stream_closes_the_connection_within_100ms() {
    let server = serve(vec![
        start(1),
        block_start(),
        chunk("a"),
        Step::WaitForClose,
    ])
    .await;
    let mut run = spawn_run(mid(&server), vec![user_text("hi")]);
    assert!(matches!(
        run.next().await,
        Some(Ok(Event {
            kind: MidOutput::TextDelta { .. },
            ..
        }))
    ));

    let cancelled_at = Instant::now();
    run.cancel.cancel();
    let closed_at = server.closed_at().await.expect("server saw the close");
    assert!(
        closed_at.saturating_duration_since(cancelled_at) < Duration::from_millis(100),
        "closed after {:?}",
        closed_at.saturating_duration_since(cancelled_at)
    );
    assert!(run.next().await.is_none(), "stream ends after cancel");
}

#[tokio::test]
async fn cancel_before_first_byte_closes_within_100ms_and_yields_nothing() {
    let server = serve(vec![Step::wait_ms(3000), chunk("late"), done()]).await;
    let mut run = spawn_run(mid(&server), vec![user_text("hi")]);
    server.request().await.expect("request arrived");

    let cancelled_at = Instant::now();
    run.cancel.cancel();
    let closed_at = server.closed_at().await.expect("server saw the close");
    assert!(closed_at.saturating_duration_since(cancelled_at) < Duration::from_millis(100));
    assert!(run.next().await.is_none());
}

#[tokio::test]
async fn cancel_message_in_the_input_stream_closes_within_100ms() {
    let server = serve(vec![
        start(1),
        block_start(),
        chunk("a"),
        Step::WaitForClose,
    ])
    .await;
    let (mut tx, rx) = futures::channel::mpsc::unbounded();
    tx.send(user_text("hi")).await.expect("send");
    let mid = mid(&server);
    let mut stream = mid.run(rx.boxed(), CancelToken::new());
    assert!(stream.next().await.is_some());

    let cancelled_at = Instant::now();
    tx.send(Event::new(
        TurnId(7),
        1,
        MidInput::Cancel(CancelTarget::Turn(TurnId(7))),
    ))
    .await
    .expect("send");
    let driver = tokio::spawn(async move { stream.next().await.is_none() });
    let closed_at = server.closed_at().await.expect("server saw the close");
    assert!(closed_at.saturating_duration_since(cancelled_at) < Duration::from_millis(100));
    assert!(driver.await.expect("join"));
}

#[tokio::test]
async fn cancel_after_done_is_a_noop() {
    let server = serve(reply(&["a"], 1, 1)).await;
    let mut run = spawn_run(mid(&server), vec![user_text("hi")]);
    let mut seen = vec![];
    while let Some(item) = run.next().await {
        seen.push(item);
    }
    assert_eq!(seen.len(), 2);
    run.cancel.cancel();
    assert!(run.rx.try_recv().is_err());
    assert_eq!(error_count(&seen), 0);
    assert!(usage_of(&seen).is_some());
}

#[tokio::test]
async fn already_cancelled_token_makes_no_request_and_emits_nothing() {
    let server = serve(reply(&["a"], 1, 1)).await;
    let mid = mid(&server);
    let cancel = CancelToken::new();
    cancel.cancel();
    let out: Vec<_> = mid
        .run(input(vec![user_text("hi")]), cancel)
        .collect()
        .await;
    assert!(out.is_empty());
    assert!(server.request().await.is_none());
}
