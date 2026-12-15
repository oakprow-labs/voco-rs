mod common;

use std::time::{Duration, Instant};

use common::*;
use futures::SinkExt;
use futures::StreamExt;
use voco_core::{
    CancelTarget, CancelToken, Event, Mid, MidInput, MidOutput, TextKind, TurnId, Usage,
};
use voco_test_sse::Step;

#[tokio::test]
async fn capabilities_are_text_in_text_out() {
    let server = serve(vec![]).await;
    let caps = mid(&server).capabilities();
    assert!(caps.takes_text && caps.emits_text);
    assert!(!caps.takes_audio && !caps.emits_audio && !caps.can_speculate);
}

#[tokio::test]
async fn request_has_documented_shape() {
    let server = serve(vec![done()]).await;
    let config = voco_mid_openai_compat::OpenAiCompatConfig::new(
        format!("{}/v1", server.url()),
        "test-model",
    )
    .api_key("sk-test")
    .system("be brief");
    let mid = voco_mid_openai_compat::OpenAiCompatMid::new(config).expect("build");
    collect(&mid, "hello there").await;

    let req = server.request().await.expect("request");
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/chat/completions");
    assert_eq!(req.header("authorization"), Some("Bearer sk-test"));
    assert!(
        req.header("content-type")
            .is_some_and(|v| v.starts_with("application/json"))
    );
    let body: serde_json::Value = serde_json::from_str(&req.body).expect("json body");
    assert_eq!(body["model"], "test-model");
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(
        body["messages"],
        serde_json::json!([
            {"role": "system", "content": "be brief"},
            {"role": "user", "content": "hello there"}
        ])
    );
}

#[tokio::test]
async fn no_key_sends_no_authorization_header_and_no_system_message() {
    let server = serve(vec![done()]).await;
    collect(&mid(&server), "hi").await;
    let req = server.request().await.expect("request");
    assert_eq!(req.header("authorization"), None);
    let body: serde_json::Value = serde_json::from_str(&req.body).expect("json body");
    assert_eq!(
        body["messages"],
        serde_json::json!([{"role": "user", "content": "hi"}])
    );
}

#[tokio::test]
async fn text_deltas_arrive_in_order_with_monotonic_seq_and_turn_id() {
    let server = serve(vec![chunk("Hel"), chunk("lo"), chunk(" world"), done()]).await;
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
async fn done_carries_usage_from_the_final_chunk() {
    let server = serve(vec![
        chunk("a"),
        Step::send("data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5,\"total_tokens\":17}}\n\n"),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(usage_of(&out), Some(Usage::new(12, 5)));
    assert!(matches!(
        out.last(),
        Some(Ok(Event {
            kind: MidOutput::Done { .. },
            ..
        }))
    ));
}

#[tokio::test]
async fn done_without_usage_chunk_reports_zero_usage() {
    let server = serve(vec![chunk("a"), done()]).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(usage_of(&out), Some(Usage::default()));
}

#[tokio::test]
async fn done_terminator_ends_the_stream_and_later_bytes_are_ignored() {
    let server = serve(vec![chunk("a"), done(), chunk("late")]).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(out.len(), 2);
}

#[tokio::test]
async fn empty_and_missing_deltas_emit_no_text_delta() {
    let server = serve(vec![
        Step::send(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n",
        ),
        Step::send("data: {\"choices\":[{\"delta\":{}, \"finish_reason\":\"stop\"}]}\n\n"),
        chunk("x"),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["x"]);
    assert_eq!(out.len(), 2);
}

#[tokio::test]
async fn comments_crlf_and_unknown_fields_are_ignored() {
    let server = serve(vec![
        Step::send(": keep-alive\r\n\r\n"),
        Step::send("event: message\r\nid: 4\r\nretry: 10\r\n"),
        Step::send("data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\r\n\r\n"),
        Step::send("data: [DONE]\r\n\r\n"),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["ok"]);
    assert_eq!(error_count(&out), 0);
}

#[tokio::test]
async fn events_split_across_writes_and_inside_utf8_are_reassembled() {
    let full = "data: {\"choices\":[{\"delta\":{\"content\":\"h\u{e9}llo\"}}]}\n\ndata: [DONE]\n\n";
    let bytes = full.as_bytes();
    let split_in_e_acute = full.find('\u{e9}').expect("char") + 1;
    let mut steps = vec![];
    for part in [
        &bytes[..5],
        &bytes[5..split_in_e_acute],
        &bytes[split_in_e_acute..],
    ] {
        steps.push(Step::Send(part.to_vec()));
        steps.push(Step::wait_ms(10));
    }
    let server = serve(steps).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["h\u{e9}llo"]);
}

#[tokio::test]
async fn malformed_data_line_gives_one_error_and_ends() {
    let server = serve(vec![
        chunk("a"),
        Step::send("data: {not json\n\n"),
        chunk("b"),
        done(),
    ])
    .await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(error_count(&out), 1);
    assert!(matches!(
        out.last(),
        Some(Ok(Event {
            kind: MidOutput::Error { .. },
            ..
        }))
    ));
    assert_eq!(usage_of(&out), None);
}

#[tokio::test]
async fn error_object_mid_stream_gives_error_with_its_message_and_ends() {
    let server = serve(vec![
        chunk("a"),
        Step::send(
            "data: {\"error\":{\"message\":\"model overloaded\",\"type\":\"server_error\"}}\n\n",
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
        })) => assert!(message.contains("model overloaded"), "{message}"),
        other => panic!("expected Error last, got {other:?}"),
    }
    assert_eq!(usage_of(&out), None);
}

#[tokio::test]
async fn http_error_status_gives_error_event() {
    let server = voco_test_sse::FakeServer::start(voco_test_sse::Script::status(
        401,
        "{\"error\":{\"message\":\"bad key\"}}",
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
async fn connection_closed_before_terminator_gives_error() {
    let server = serve(vec![chunk("a")]).await;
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
    let config =
        voco_mid_openai_compat::OpenAiCompatConfig::new(format!("http://127.0.0.1:{port}/v1"), "m");
    let mid = voco_mid_openai_compat::OpenAiCompatMid::new(config).expect("build");
    let out = collect(&mid, "hi").await;
    assert_eq!(error_count(&out), 1);
}

#[tokio::test]
async fn partial_text_makes_no_request() {
    let server = serve(vec![done()]).await;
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
    let server = serve(vec![chunk("a"), Step::WaitForClose]).await;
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
    let server = serve(vec![chunk("a"), Step::WaitForClose]).await;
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
    let server = serve(vec![chunk("a"), done()]).await;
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
    let server = serve(vec![chunk("a"), done()]).await;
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
