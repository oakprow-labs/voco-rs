mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{connect, fake, instant, of_kind};
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use serde_json::json;
use voco_core::{
    CancelToken, Capabilities, EchoMid, Error, Event, EventStream, LoopbackAudioMid, Mid, MidInput,
    MidOutput, ScriptedTts,
};
use voco_mcp::{McpServer, ServeError, ServerOptions};

#[tokio::test]
async fn initialize_names_the_server_and_lists_the_four_tools() {
    let (client_end, server_end) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(server_end);
    tokio::spawn(McpServer::with_fakes(instant()).serve(read, write));
    let (read, write) = tokio::io::split(client_end);
    let mut client = common::Client::new(read, write);
    let init = client.initialize().await;
    assert_eq!(init["result"]["serverInfo"]["name"], json!("voco-mcp"));
    assert!(init["result"]["capabilities"]["tools"].is_object());

    let tools = client.request("tools/list", json!({})).await;
    let mut names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["cancel", "send_text", "start_session", "stream_events"]
    );
}

#[tokio::test]
async fn a_turn_streams_mid_then_tts_events_and_returns_to_idle() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let fresh = client.events(&session, 0).await;
    assert_eq!(fresh["state"], json!("idle"));
    assert_eq!(fresh["events"], json!([]));
    assert_eq!(fresh["next_cursor"], json!(0));

    let sent = client
        .ok("send_text", json!({"session_id": session, "text": "hello"}))
        .await;
    let turn = sent["turn_id"].as_u64().unwrap();
    let page = client.wait_for_state(&session, "idle").await;
    let events = &page["events"];
    assert_eq!(page["next_cursor"], json!(4));
    assert_eq!(
        events[0],
        json!({"v": 1, "stage": "mid", "turn_id": turn, "seq": 0,
               "kind": {"type": "text_delta", "text": "echo: hello"}})
    );
    assert_eq!(events[1]["stage"], json!("mid"));
    assert_eq!(events[1]["kind"]["type"], json!("done"));
    assert_eq!(events[2]["stage"], json!("tts"));
    assert_eq!(events[2]["kind"]["type"], json!("audio"));
    assert_eq!(events[2]["kind"]["covers_text_range"], json!([0, 11]));
    assert_eq!(
        events[2]["kind"]["audio"],
        json!({"id": 0, "sample_rate": 16000, "samples": 176})
    );
    assert_eq!(events[3]["stage"], json!("tts"));
    assert_eq!(events[3]["kind"]["type"], json!("done"));
    for event in events.as_array().unwrap() {
        assert_eq!(event["turn_id"], json!(turn));
    }
}

#[tokio::test]
async fn a_second_turn_gets_the_next_turn_id_and_appends_its_events() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let first = client
        .ok("send_text", json!({"session_id": session, "text": "one"}))
        .await["turn_id"]
        .as_u64()
        .unwrap();
    client.wait_for_state(&session, "idle").await;
    let second = client
        .ok("send_text", json!({"session_id": session, "text": "two"}))
        .await["turn_id"]
        .as_u64()
        .unwrap();
    assert_eq!(second, first + 1);
    client.wait_for_state(&session, "idle").await;

    let tail = client.events(&session, 4).await;
    assert_eq!(tail["next_cursor"], json!(8));
    let events = &tail["events"];
    assert_eq!(events.as_array().unwrap().len(), 4);
    assert_eq!(events[0]["kind"]["text"], json!("echo: two"));
    assert_eq!(events[2]["kind"]["audio"]["id"], json!(1));
    for event in events.as_array().unwrap() {
        assert_eq!(event["turn_id"], json!(second));
    }
}

#[tokio::test]
async fn sessions_keep_separate_event_logs() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let a = client.start_session().await;
    let b = client.start_session().await;
    assert_ne!(a, b);
    client
        .ok("send_text", json!({"session_id": a, "text": "only a"}))
        .await;
    client.wait_for_state(&a, "idle").await;
    assert_eq!(client.events(&a, 0).await["next_cursor"], json!(4));
    assert_eq!(client.events(&b, 0).await["events"], json!([]));
}

#[tokio::test]
async fn the_cursor_at_the_end_is_empty_and_past_it_is_an_error() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    client.wait_for_state(&session, "idle").await;

    let under = client.events(&session, 3).await;
    assert_eq!(under["events"].as_array().unwrap().len(), 1);
    assert_eq!(under["next_cursor"], json!(4));
    let at = client.events(&session, 4).await;
    assert_eq!(at["events"], json!([]));
    assert_eq!(at["next_cursor"], json!(4));
    let over = client
        .err("stream_events", json!({"session_id": session, "cursor": 5}))
        .await;
    assert_eq!(over, "cursor_out_of_range");
}

#[tokio::test]
async fn the_cursor_defaults_to_the_start() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    client.wait_for_state(&session, "idle").await;
    let page = client
        .ok("stream_events", json!({"session_id": session}))
        .await;
    assert_eq!(page["events"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn an_unknown_session_id_is_an_error_for_every_session_tool() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    client.start_session().await;
    let missing = json!({"session_id": "no-such-session"});
    assert_eq!(
        client
            .err(
                "send_text",
                json!({"session_id": "no-such-session", "text": "hi"})
            )
            .await,
        "unknown_session"
    );
    assert_eq!(
        client.err("stream_events", missing.clone()).await,
        "unknown_session"
    );
    assert_eq!(client.err("cancel", missing).await, "unknown_session");
}

#[tokio::test]
async fn cancel_before_any_turn_closes_the_session_with_no_turn_to_stop() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let cancelled = client.ok("cancel", json!({"session_id": session})).await;
    assert_eq!(cancelled["cancelled_turn"], json!(null));
    assert_eq!(cancelled["state"], json!("cancelled"));
    let page = client.events(&session, 0).await;
    assert_eq!(page["state"], json!("cancelled"));
    assert_eq!(page["events"], json!([]));
}

#[tokio::test]
async fn cancel_during_a_turn_stops_its_audio_within_100_ms() {
    let mut run = fake(ServerOptions::default()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let text = "x".repeat(2_000);
    let turn = client
        .ok("send_text", json!({"session_id": session, "text": text}))
        .await["turn_id"]
        .as_u64()
        .unwrap();
    client.wait_for_event(&session, "tts", "audio").await;
    let playing = client.events(&session, 0).await;
    assert_eq!(playing["state"], json!("responding"));

    let started = Instant::now();
    let cancelled = client.ok("cancel", json!({"session_id": session})).await;
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(100),
        "cancel took {elapsed:?}"
    );
    assert_eq!(cancelled["cancelled_turn"], json!(turn));
    assert_eq!(cancelled["state"], json!("cancelled"));

    let at_cancel = client.events(&session, 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let later = client.events(&session, 0).await;
    assert_eq!(later["state"], json!("cancelled"));
    assert_eq!(later["events"], at_cancel["events"]);
    assert!(of_kind(&later["events"], "tts", "done").is_empty());
}

#[tokio::test]
async fn cancel_after_a_turn_ends_keeps_its_events_and_stops_no_turn() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "done"}))
        .await;
    let finished = client.wait_for_state(&session, "idle").await;
    let cancelled = client.ok("cancel", json!({"session_id": session})).await;
    assert_eq!(cancelled["cancelled_turn"], json!(null));
    let page = client.events(&session, 0).await;
    assert_eq!(page["state"], json!("cancelled"));
    assert_eq!(page["events"], finished["events"]);
}

#[tokio::test]
async fn cancel_twice_succeeds_and_the_second_stops_nothing() {
    let mut run = fake(ServerOptions::default()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok(
            "send_text",
            json!({"session_id": session, "text": "y".repeat(2_000)}),
        )
        .await;
    client.wait_for_event(&session, "tts", "audio").await;
    let first = client.ok("cancel", json!({"session_id": session})).await;
    assert!(first["cancelled_turn"].is_u64());
    let second = client.ok("cancel", json!({"session_id": session})).await;
    assert_eq!(second["cancelled_turn"], json!(null));
    assert_eq!(second["state"], json!("cancelled"));
}

#[tokio::test]
async fn send_text_to_a_cancelled_session_is_an_error() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client.ok("cancel", json!({"session_id": session})).await;
    let code = client
        .err("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    assert_eq!(code, "session_cancelled");
    assert_eq!(client.events(&session, 0).await["events"], json!([]));
}

#[tokio::test]
async fn send_text_while_a_turn_runs_is_an_error_and_leaves_the_turn_running() {
    let mut run = fake(ServerOptions::default()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok(
            "send_text",
            json!({"session_id": session, "text": "z".repeat(500)}),
        )
        .await;
    let code = client
        .err("send_text", json!({"session_id": session, "text": "again"}))
        .await;
    assert_eq!(code, "turn_in_progress");
    let page = client.wait_for_state(&session, "idle").await;
    assert_eq!(of_kind(&page["events"], "mid", "text_delta").len(), 1);
    assert_eq!(of_kind(&page["events"], "tts", "done").len(), 1);
}

#[tokio::test]
async fn empty_text_is_rejected_and_starts_no_turn() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let code = client
        .err("send_text", json!({"session_id": session, "text": ""}))
        .await;
    assert_eq!(code, "empty_text");
    let page = client.events(&session, 0).await;
    assert_eq!(page["state"], json!("idle"));
    assert_eq!(page["events"], json!([]));
}

#[tokio::test]
async fn missing_arguments_are_a_tool_error_and_start_no_turn() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let reply = client
        .call("send_text", json!({"session_id": session}))
        .await;
    assert!(reply.is_error);
    let page = client.events(&session, 0).await;
    assert_eq!(page["state"], json!("idle"));
    assert_eq!(page["events"], json!([]));
}

#[tokio::test]
async fn the_session_limit_admits_up_to_it_and_refuses_one_over() {
    let mut run = fake(instant().max_sessions(2)).await;
    let client = &mut run.client;
    let first = client.start_session().await;
    client.start_session().await;
    assert_eq!(
        client.err("start_session", json!({})).await,
        "session_limit"
    );
    client.ok("cancel", json!({"session_id": first})).await;
    client.start_session().await;
    assert_eq!(
        client.err("start_session", json!({})).await,
        "session_limit"
    );
}

#[tokio::test]
async fn a_limit_of_one_admits_one_session() {
    let mut run = fake(instant().max_sessions(1)).await;
    let client = &mut run.client;
    client.start_session().await;
    assert_eq!(
        client.err("start_session", json!({})).await,
        "session_limit"
    );
}

#[tokio::test]
async fn the_default_limit_is_eight_live_sessions() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    for _ in 0..8 {
        client.start_session().await;
    }
    assert_eq!(
        client.err("start_session", json!({})).await,
        "session_limit"
    );
}

struct FailingMid;

impl Mid for FailingMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        stream::iter([Err(Error::Backend("model unavailable".into()))]).boxed()
    }
}

#[tokio::test]
async fn a_failing_mid_ends_the_turn_with_a_mid_error_event() {
    let server = McpServer::new(
        Arc::new(FailingMid),
        Arc::new(ScriptedTts::new()),
        instant(),
    )
    .unwrap();
    let mut run = connect(server).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    let turn = client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await["turn_id"]
        .clone();
    let page = client.wait_for_state(&session, "idle").await;
    let errors = of_kind(&page["events"], "mid", "error");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["turn_id"], turn);
    assert!(
        errors[0]["kind"]["message"]
            .as_str()
            .unwrap()
            .contains("model unavailable")
    );
    assert!(of_kind(&page["events"], "tts", "audio").is_empty());
    client
        .ok("send_text", json!({"session_id": session, "text": "again"}))
        .await;
}

#[test]
fn a_mid_that_does_not_take_and_emit_text_is_refused() {
    let result = McpServer::new(
        Arc::new(LoopbackAudioMid::new()),
        Arc::new(ScriptedTts::new()),
        ServerOptions::default(),
    );
    assert!(matches!(result, Err(ServeError::Unsupported(_))));
}

#[test]
fn a_tts_that_does_not_emit_audio_is_refused() {
    struct Silent;
    impl voco_core::Tts for Silent {
        fn capabilities(&self) -> Capabilities {
            Capabilities::default().takes_text(true)
        }
        fn run(
            &self,
            _input: BoxStream<'static, Event<voco_core::TtsInput>>,
            _cancel: CancelToken,
        ) -> EventStream<voco_core::TtsOutput> {
            stream::empty().boxed()
        }
    }
    let result = McpServer::new(
        Arc::new(EchoMid::new()),
        Arc::new(Silent),
        ServerOptions::default(),
    );
    assert!(matches!(result, Err(ServeError::Unsupported(_))));
}

#[tokio::test]
async fn serve_returns_when_the_client_closes_the_connection() {
    let run = fake(instant()).await;
    drop(run.client);
    let result = tokio::time::timeout(Duration::from_secs(5), run.server)
        .await
        .unwrap()
        .unwrap();
    assert!(result.is_ok(), "{result:?}");
}
