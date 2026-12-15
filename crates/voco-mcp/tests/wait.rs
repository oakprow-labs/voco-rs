mod common;

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use common::{Client, Running, connect, fake, instant, of_kind};
use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures::stream::{self, BoxStream};
use serde_json::{Value, json};
use tokio::time::error::Elapsed;
use voco_core::{
    CancelToken, Capabilities, Event, EventStream, Mid, MidInput, MidOutput, ScriptedTts, TurnId,
};
use voco_mcp::{McpServer, ServeError};

const LIMIT: Duration = Duration::from_secs(20);
const PROMPT: Duration = Duration::from_secs(2);
const LONG_WAIT: u64 = 10_000;
const PAUSED_LIMIT: Duration = Duration::from_secs(31);

struct GatedMid {
    output: Mutex<Option<UnboundedReceiver<Event<MidOutput>>>>,
}

impl Mid for GatedMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        match self
            .output
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            Some(output) => output.map(Ok).boxed(),
            None => stream::empty().boxed(),
        }
    }
}

async fn gated() -> Result<(Running, UnboundedSender<Event<MidOutput>>), ServeError> {
    let (sender, receiver) = mpsc::unbounded();
    let mid = GatedMid {
        output: Mutex::new(Some(receiver)),
    };
    let server = McpServer::new(Arc::new(mid), Arc::new(ScriptedTts::new()), instant())?;
    Ok((connect(server).await, sender))
}

fn delta(seq: u64, text: &str) -> Event<MidOutput> {
    Event::new(
        TurnId(0),
        seq,
        MidOutput::TextDelta {
            text: text.to_owned(),
        },
    )
}

async fn limited<F: Future>(test: F) -> Result<F::Output, Elapsed> {
    tokio::time::timeout(LIMIT, test).await
}

async fn responding_session<R, W>(client: &mut Client<R, W>) -> String
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    session
}

async fn timed<R, W>(client: &mut Client<R, W>, arguments: Value) -> (Value, Duration)
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let started = Instant::now();
    let page = client.ok("stream_events", arguments).await;
    (page, started.elapsed())
}

#[tokio::test]
async fn the_input_schema_offers_an_optional_integer_wait_ms() {
    limited(async {
        let mut run = fake(instant()).await;
        let tools = run.client.request("tools/list", json!({})).await;
        let stream = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == json!("stream_events"))
            .unwrap()
            .clone();
        let schema = &stream["inputSchema"];
        assert_eq!(schema["properties"]["wait_ms"]["type"], json!("integer"));
        assert!(
            schema["properties"]["wait_ms"]["description"]
                .as_str()
                .unwrap()
                .contains("30000")
        );
        let required = schema["required"].as_array().cloned().unwrap_or_default();
        assert!(!required.contains(&json!("wait_ms")));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_returns_at_once_when_events_are_already_at_the_cursor() {
    limited(async {
        let (mut run, mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        mid.unbounded_send(delta(0, "ready")).unwrap();
        client.wait_for_event(&session, "mid", "text_delta").await;

        let (page, elapsed) = timed(
            client,
            json!({"session_id": session, "cursor": 0, "wait_ms": LONG_WAIT}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["state"], json!("responding"));
        assert_eq!(page["events"][0]["kind"]["text"], json!("ready"));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_returns_when_a_new_event_is_recorded() {
    limited(async {
        let (mut run, mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            mid.unbounded_send(delta(0, "late")).unwrap();
            tokio::time::sleep(LIMIT).await;
            drop(mid);
        });

        let (page, elapsed) = timed(
            client,
            json!({"session_id": session, "cursor": 0, "wait_ms": LONG_WAIT}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["state"], json!("responding"));
        let deltas = of_kind(&page["events"], "mid", "text_delta");
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0]["kind"]["text"], json!("late"));
        assert!(page["next_cursor"].as_u64().unwrap() >= 1);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_at_the_end_of_the_events_waits_for_the_next_one() {
    limited(async {
        let (mut run, mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        mid.unbounded_send(delta(0, "first")).unwrap();
        let first = client.wait_for_event(&session, "tts", "audio").await;
        let end = first["next_cursor"].as_u64().unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            mid.unbounded_send(delta(1, "second")).unwrap();
            tokio::time::sleep(LIMIT).await;
            drop(mid);
        });

        let (page, elapsed) = timed(
            client,
            json!({"session_id": session, "cursor": end, "wait_ms": LONG_WAIT}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["events"][0]["kind"]["text"], json!("second"));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_with_no_new_event_returns_empty_once_wait_ms_has_passed() {
    limited(async {
        let (mut run, _mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;

        let (page, elapsed) = timed(
            client,
            json!({"session_id": session, "cursor": 0, "wait_ms": 300}),
        )
        .await;
        assert!(
            elapsed >= Duration::from_millis(300),
            "returned after {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_millis(300) + PROMPT,
            "returned after {elapsed:?}"
        );
        assert_eq!(page["events"], json!([]));
        assert_eq!(page["next_cursor"], json!(0));
        assert_eq!(page["state"], json!("responding"));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_returns_when_the_turn_ends() {
    limited(async {
        let (mut run, mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(mid);
        });

        let (page, elapsed) = timed(
            client,
            json!({"session_id": session, "cursor": 0, "wait_ms": LONG_WAIT}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["state"], json!("idle"));
        assert_eq!(page["events"], json!([]));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_returns_when_the_session_is_cancelled_and_does_not_block_cancel() {
    limited(async {
        let (mut run, _mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;

        let started = Instant::now();
        let waiting = client
            .begin_call(
                "stream_events",
                json!({"session_id": session, "cursor": 0, "wait_ms": LONG_WAIT}),
            )
            .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let cancelling = client
            .begin_call("cancel", json!({"session_id": session}))
            .await;
        let replies = client.replies(&[waiting, cancelling]).await;
        let elapsed = started.elapsed();

        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert!(!replies[0].is_error, "{}", replies[0].content);
        assert!(!replies[1].is_error, "{}", replies[1].content);
        assert_eq!(replies[0].content["state"], json!("cancelled"));
        assert_eq!(replies[0].content["events"], json!([]));
        assert_eq!(replies[1].content["cancelled_turn"], json!(0));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_above_the_cap_is_clamped_not_refused() {
    limited(async {
        let (mut run, mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            mid.unbounded_send(delta(0, "capped")).unwrap();
            tokio::time::sleep(LIMIT).await;
            drop(mid);
        });

        let (page, elapsed) = timed(
            client,
            json!({"session_id": session, "cursor": 0, "wait_ms": u64::MAX}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["events"][0]["kind"]["text"], json!("capped"));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn no_wait_ms_and_a_wait_ms_of_zero_return_at_once_as_before() {
    limited(async {
        let (mut run, _mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        for arguments in [
            json!({"session_id": session}),
            json!({"session_id": session, "cursor": 0}),
            json!({"session_id": session, "cursor": 0, "wait_ms": 0}),
        ] {
            let (page, elapsed) = timed(client, arguments.clone()).await;
            assert!(elapsed < PROMPT, "{arguments} waited {elapsed:?}");
            assert_eq!(
                page,
                json!({"events": [], "next_cursor": 0, "state": "responding"})
            );
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_on_a_session_that_is_not_responding_returns_at_once() {
    limited(async {
        let mut run = fake(instant()).await;
        let client = &mut run.client;
        let idle = client.start_session().await;
        let (page, elapsed) = timed(
            client,
            json!({"session_id": idle, "cursor": 0, "wait_ms": LONG_WAIT}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["state"], json!("idle"));

        let cancelled = client.start_session().await;
        client.ok("cancel", json!({"session_id": cancelled})).await;
        let (page, elapsed) = timed(
            client,
            json!({"session_id": cancelled, "cursor": 0, "wait_ms": LONG_WAIT}),
        )
        .await;
        assert!(elapsed < PROMPT, "waited {elapsed:?}");
        assert_eq!(page["state"], json!("cancelled"));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_wait_keeps_the_existing_error_codes() {
    limited(async {
        let (mut run, _mid) = gated().await.unwrap();
        let client = &mut run.client;
        let session = responding_session(client).await;
        let started = Instant::now();
        assert_eq!(
            client
                .err(
                    "stream_events",
                    json!({"session_id": session, "cursor": 1, "wait_ms": LONG_WAIT})
                )
                .await,
            "cursor_out_of_range"
        );
        assert_eq!(
            client
                .err(
                    "stream_events",
                    json!({"session_id": "no-such-session", "wait_ms": LONG_WAIT})
                )
                .await,
            "unknown_session"
        );
        assert!(started.elapsed() < PROMPT);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_client_reads_a_whole_turn_with_waits_instead_of_polling() {
    limited(async {
        let mut run = fake(Default::default()).await;
        let client = &mut run.client;
        let session = client.start_session().await;
        client
            .ok(
                "send_text",
                json!({"session_id": session, "text": "x".repeat(400)}),
            )
            .await;
        let mut cursor = 0;
        let mut events = Vec::new();
        let mut calls = 0;
        loop {
            let page = client
                .ok(
                    "stream_events",
                    json!({"session_id": session, "cursor": cursor, "wait_ms": LONG_WAIT}),
                )
                .await;
            calls += 1;
            events.extend(page["events"].as_array().unwrap().iter().cloned());
            cursor = page["next_cursor"].as_u64().unwrap();
            if page["state"] != json!("responding") {
                assert_eq!(page["state"], json!("idle"));
                break;
            }
        }
        assert_eq!(cursor, events.len() as u64);
        assert_eq!(of_kind(&Value::Array(events), "tts", "done").len(), 1);
        assert!(calls <= 5, "{calls} calls");
    })
    .await
    .unwrap();
}

async fn pending_until_then_returns(
    wait_ms: u64,
    returns_at: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut run, _mid) = gated().await?;
    let client = &mut run.client;
    let session = responding_session(client).await;

    let started = tokio::time::Instant::now();
    let id = client
        .begin_call(
            "stream_events",
            json!({"session_id": session, "cursor": 0, "wait_ms": wait_ms}),
        )
        .await;
    let just_before = returns_at - Duration::from_millis(1);
    assert!(
        client.reply_within(id, just_before).await.is_none(),
        "wait_ms {wait_ms} returned before {just_before:?}"
    );
    let reply = client.reply_within(id, PAUSED_LIMIT).await.ok_or(format!(
        "wait_ms {wait_ms} still pending after {PAUSED_LIMIT:?}"
    ))?;
    assert_eq!(started.elapsed(), returns_at, "wait_ms {wait_ms}");
    assert!(!reply.is_error, "{}", reply.content);
    assert_eq!(
        reply.content,
        json!({"events": [], "next_cursor": 0, "state": "responding"})
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_wait_is_pending_one_millisecond_before_wait_ms_and_returns_exactly_at_it() {
    pending_until_then_returns(300, Duration::from_millis(300))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_wait_of_u64_max_returns_exactly_at_the_30_s_cap() {
    pending_until_then_returns(u64::MAX, Duration::from_secs(30))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_wait_one_millisecond_over_the_cap_returns_exactly_at_the_30_s_cap() {
    pending_until_then_returns(30_001, Duration::from_secs(30))
        .await
        .unwrap();
}
