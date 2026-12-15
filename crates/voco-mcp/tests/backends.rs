mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use common::{connect, instant, of_kind};
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use serde_json::json;
use voco_core::{
    AudioFrame, CancelToken, Capabilities, EchoMid, Event, EventStream, Mid, MidInput, MidOutput,
    ScriptedTts, Tts, TtsInput, TtsOutput,
};
use voco_mcp::{McpServer, ServeError};

#[derive(Default)]
struct Probe {
    token: Mutex<Option<CancelToken>>,
    dropped: Arc<AtomicBool>,
}

impl Probe {
    fn cancelled(&self) -> bool {
        self.token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(CancelToken::is_cancelled)
    }

    fn dropped(&self) -> bool {
        self.dropped.load(Ordering::Acquire)
    }
}

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct EndlessTts(Arc<Probe>);

impl Tts for EndlessTts {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_audio(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        *self.0.token.lock().unwrap_or_else(PoisonError::into_inner) = Some(cancel);
        let flag = DropFlag(Arc::clone(&self.0.dropped));
        stream::unfold((0u64, input, flag), |(seq, input, flag)| async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let event = Event::new(
                voco_core::TurnId(0),
                seq,
                TtsOutput::Audio {
                    frame: AudioFrame::new(vec![0.0; 80], 16_000),
                    covers_text_range: 0..0,
                },
            );
            Some((Ok(event), (seq + 1, input, flag)))
        })
        .boxed()
    }
}

async fn endless() -> Result<(common::Running, Arc<Probe>), ServeError> {
    let probe = Arc::new(Probe::default());
    let server = McpServer::new(
        Arc::new(EchoMid::new()),
        Arc::new(EndlessTts(Arc::clone(&probe))),
        instant(),
    )?;
    Ok((connect(server).await, probe))
}

async fn within(limit: Duration, probe: &Probe) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if probe.cancelled() && probe.dropped() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    probe.cancelled() && probe.dropped()
}

#[tokio::test]
async fn cancel_reaches_the_tts_token_and_drops_its_stream_within_100_ms() {
    let (mut run, probe) = endless().await.unwrap();
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    client.wait_for_event(&session, "tts", "audio").await;
    assert!(!probe.cancelled());
    assert!(!probe.dropped());

    let started = Instant::now();
    client.ok("cancel", json!({"session_id": session})).await;
    assert!(
        within(Duration::from_millis(100), &probe).await,
        "after {:?}: token cancelled {}, stream dropped {}",
        started.elapsed(),
        probe.cancelled(),
        probe.dropped()
    );
}

#[tokio::test]
async fn a_tts_that_ignores_cancel_records_nothing_after_cancel_returns() {
    let (mut run, _probe) = endless().await.unwrap();
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    client.wait_for_event(&session, "tts", "audio").await;
    client.ok("cancel", json!({"session_id": session})).await;
    let at_cancel = client.events(&session, 0).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let later = client.events(&session, 0).await;
    assert_eq!(later["events"], at_cancel["events"]);
    assert_eq!(later["state"], json!("cancelled"));
}

#[tokio::test]
async fn closing_the_connection_cancels_running_turns() {
    let (run, probe) = endless().await.unwrap();
    let mut client = run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    client.wait_for_event(&session, "tts", "audio").await;
    drop(client);
    tokio::time::timeout(Duration::from_secs(5), run.server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        within(Duration::from_millis(100), &probe).await,
        "token cancelled {}, stream dropped {}",
        probe.cancelled(),
        probe.dropped()
    );
}

struct HangingTts(Arc<Probe>);

impl Tts for HangingTts {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_audio(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        *self.0.token.lock().unwrap_or_else(PoisonError::into_inner) = Some(cancel);
        let flag = DropFlag(Arc::clone(&self.0.dropped));
        let frame = Event::new(
            voco_core::TurnId(0),
            0,
            TtsOutput::Audio {
                frame: AudioFrame::new(vec![0.0; 80], 16_000),
                covers_text_range: 0..0,
            },
        );
        stream::iter([Ok(frame)])
            .chain(stream::pending())
            .chain(stream::once(async move {
                drop((input, flag));
                Ok(Event::new(voco_core::TurnId(0), 1, TtsOutput::Done))
            }))
            .boxed()
    }
}

#[tokio::test]
async fn cancel_drops_a_tts_stream_that_waits_without_emitting() {
    let probe = Arc::new(Probe::default());
    let server = McpServer::new(
        Arc::new(EchoMid::new()),
        Arc::new(HangingTts(Arc::clone(&probe))),
        instant(),
    )
    .unwrap();
    let mut run = connect(server).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    client.wait_for_event(&session, "tts", "audio").await;
    assert!(!probe.dropped());
    client.ok("cancel", json!({"session_id": session})).await;
    assert!(
        within(Duration::from_millis(100), &probe).await,
        "token cancelled {}, stream dropped {}",
        probe.cancelled(),
        probe.dropped()
    );
}

struct PanickingMid;

impl Mid for PanickingMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    #[allow(clippy::panic)]
    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        stream::poll_fn(|_| panic!("the mid crashed")).boxed()
    }
}

#[tokio::test]
async fn a_panicking_mid_ends_the_turn_with_an_error_and_the_session_takes_text_again() {
    let server = McpServer::new(
        Arc::new(PanickingMid),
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
    assert_eq!(errors.len(), 1, "{}", page["events"]);
    assert_eq!(errors[0]["turn_id"], turn);
    client
        .ok("send_text", json!({"session_id": session, "text": "again"}))
        .await;
}
