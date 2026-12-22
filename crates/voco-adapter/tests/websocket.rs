#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{SinkExt, StreamExt, stream};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};
use voco_adapter::{
    AdapterMid, AdapterOptions, AdapterStt, AdapterTts, Channel, Launch, WebSocketLaunch,
};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, Mid, MidInput, MidOutput, Stt, SttEvent,
    TextKind, Tts, TtsInput, TtsOutput, TurnId, Usage,
};

const GUARD: Duration = Duration::from_secs(30);
const HUNDRED_MS: Duration = Duration::from_millis(100);

async fn guarded<F: std::future::Future>(body: F) -> F::Output {
    timeout(GUARD, body).await.expect("the test must not hang")
}

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(Duration::from_millis(400))
        .exit_grace(Duration::from_millis(50))
}

fn stt_caps() -> Value {
    json!({"takes_audio": true, "emits_text": true, "sample_rates": [16000]})
}

fn tts_caps() -> Value {
    json!({"takes_text": true, "emits_audio": true, "sample_rates": [16000]})
}

struct WsIo {
    ws: WebSocketStream<TcpStream>,
}

impl WsIo {
    async fn recv(&mut self) -> Option<(Value, Option<Vec<f32>>)> {
        let text = loop {
            match self.ws.next().await?.ok()? {
                Message::Text(text) => break text,
                Message::Close(_) => return None,
                Message::Binary(_) => panic!("a binary message with no line before it"),
                _ => {}
            }
        };
        assert!(
            !text.as_str().ends_with('\n'),
            "a line message has no newline"
        );
        let message: Value = serde_json::from_str(text.as_str()).expect("host sent valid JSON");
        let Some(count) = message["audio"]["samples"].as_u64() else {
            return Some((message, None));
        };
        if count == 0 {
            return Some((message, Some(Vec::new())));
        }
        let Message::Binary(bytes) = self.ws.next().await?.ok()? else {
            panic!("audio announced but no binary message follows");
        };
        assert_eq!(bytes.len() as u64, count * 4);
        let samples = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Some((message, Some(samples)))
    }

    async fn until(&mut self, kind: &str) -> Option<Value> {
        loop {
            let (message, _) = self.recv().await?;
            if message["type"] == kind {
                return Some(message);
            }
        }
    }

    async fn send(&mut self, message: Value) {
        let _ = self.ws.send(Message::text(message.to_string())).await;
    }

    async fn samples(&mut self, samples: &[f32]) {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let _ = self.ws.send(Message::binary(bytes)).await;
    }

    async fn hello(&mut self, role: &str, capabilities: Value) -> Option<()> {
        let (hello, _) = self.recv().await?;
        assert_eq!(hello, json!({"v": 1, "type": "hello", "role": role}));
        self.send(json!({"v": 1, "type": "hello", "role": role, "capabilities": capabilities}))
            .await;
        Some(())
    }

    async fn tts_audio(&mut self, seq: u64, samples: &[f32]) {
        self.send(
            json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": seq, "kind": {
                "type": "audio",
                "audio": {"id": seq, "sample_rate": 16000, "samples": samples.len()},
                "covers_text_range": [0, 1]
            }}),
        )
        .await;
        self.samples(samples).await;
    }
}

struct WsPeer {
    addr: SocketAddr,
}

impl WsPeer {
    async fn spawn<F, Fut>(script: F) -> Self
    where
        F: Fn(usize, WsIo) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let script = Arc::new(script);
        let count = Arc::new(AtomicUsize::new(0));
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let n = count.fetch_add(1, Ordering::SeqCst);
                let script = script.clone();
                tokio::spawn(async move {
                    if let Ok(ws) = accept_async(stream).await {
                        script(n, WsIo { ws }).await;
                    }
                });
            }
        });
        Self { addr }
    }

    fn launch(&self) -> WebSocketLaunch {
        WebSocketLaunch::new(format!("ws://{}", self.addr))
    }
}

fn backend_message<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Backend(message)) => message,
        other => panic!("expected a backend error, got {other:?}"),
    }
}

fn tts_input(items: Vec<TtsInput>) -> futures::stream::BoxStream<'static, Event<TtsInput>> {
    let events: Vec<_> = items
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(TurnId(7), seq, kind))
        .collect();
    stream::iter(events).boxed()
}

fn text_input(seq: u64) -> Event<TtsInput> {
    Event::new(
        TurnId(7),
        seq,
        TtsInput::Text {
            delta: "long".into(),
        },
    )
}

#[tokio::test]
async fn capabilities_come_from_the_handshake() {
    guarded(async {
        let peer = WsPeer::spawn(|_, mut io| async move {
            io.hello("stt", stt_caps()).await;
            io.until("never").await;
        })
        .await;
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        assert_eq!(
            stt.capabilities(),
            Capabilities::default()
                .takes_audio(true)
                .emits_text(true)
                .sample_rates(vec![16000])
        );
    })
    .await;
}

#[tokio::test]
async fn an_stt_run_sends_audio_and_end_and_reads_the_events() {
    guarded(async {
        let samples: Vec<f32> = (0..480_000)
            .map(|i| f32::from_bits(0x3f00_0000 ^ i))
            .collect();
        let (seen_tx, seen_rx) = oneshot::channel();
        let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
        let peer = WsPeer::spawn(move |n, mut io| {
            let seen_tx = seen_tx.clone();
            async move {
                io.hello("stt", stt_caps()).await;
                if n == 0 {
                    return;
                }
                let mut seen = Vec::new();
                while let Some((message, audio)) = io.recv().await {
                    let end = message["type"] == "end";
                    seen.push((message, audio));
                    if end {
                        break;
                    }
                }
                io.send(json!({"v": 1, "stage": "stt", "turn_id": 0, "seq": 0,
                    "kind": {"type": "final", "text": "hi", "start_ms": 0, "end_ms": 10}}))
                    .await;
                if let Some(tx) = seen_tx.lock().unwrap().take() {
                    let _ = tx.send(seen);
                }
                let _ = io.ws.close(None).await;
            }
        })
        .await;
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let frames = stream::iter(vec![AudioFrame::new(samples.clone(), 48_000)]).boxed();
        let events: Vec<_> = stt.run(frames, CancelToken::new()).collect().await;
        assert_eq!(
            events,
            vec![Ok(Event::new(
                TurnId(0),
                0,
                SttEvent::Final {
                    text: "hi".into(),
                    start_ms: 0,
                    end_ms: 10
                }
            ))]
        );
        let seen = seen_rx.await.unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(
            seen[0].0,
            json!({"v": 1, "type": "audio",
                "audio": {"id": 0, "sample_rate": 48000, "samples": 480000}})
        );
        let received: Vec<u32> = seen[0]
            .1
            .as_ref()
            .unwrap()
            .iter()
            .map(|s| s.to_bits())
            .collect();
        let sent: Vec<u32> = samples.iter().map(|s| s.to_bits()).collect();
        assert_eq!(received, sent);
        assert_eq!(seen[1].0, json!({"v": 1, "type": "end"}));
    })
    .await;
}

#[tokio::test]
async fn a_tts_run_sends_text_and_flush_and_reads_audio_and_done() {
    guarded(async {
        let (seen_tx, seen_rx) = oneshot::channel();
        let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
        let peer = WsPeer::spawn(move |n, mut io| {
            let seen_tx = seen_tx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 {
                    return;
                }
                io.until("flush").await;
                io.tts_audio(0, &[0.25; 160]).await;
                io.send(json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": 1,
                    "kind": {"type": "done"}}))
                    .await;
                let end = io.until("end").await;
                if let Some(tx) = seen_tx.lock().unwrap().take() {
                    let _ = tx.send(end);
                }
                let _ = io.ws.close(None).await;
            }
        })
        .await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = tts_input(vec![
            TtsInput::Text {
                delta: "a\"b".into(),
            },
            TtsInput::Flush,
        ]);
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        assert_eq!(
            events,
            vec![
                Ok(Event::new(
                    TurnId(7),
                    0,
                    TtsOutput::Audio {
                        frame: AudioFrame::new(vec![0.25; 160], 16_000),
                        covers_text_range: 0..1,
                    }
                )),
                Ok(Event::new(TurnId(7), 1, TtsOutput::Done)),
            ]
        );
        assert_eq!(
            seen_rx.await.unwrap().unwrap(),
            json!({"v": 1, "type": "end"})
        );
    })
    .await;
}

fn streaming_tts_peer(
    cancelled_at: oneshot::Sender<(Instant, Value)>,
) -> impl std::future::Future<Output = WsPeer> {
    let cancelled_at = Arc::new(Mutex::new(Some(cancelled_at)));
    WsPeer::spawn(move |n, mut io| {
        let cancelled_at = cancelled_at.clone();
        async move {
            io.hello("tts", tts_caps()).await;
            if n == 0 || io.until("text").await.is_none() {
                return;
            }
            let mut seq = 0;
            loop {
                io.tts_audio(seq, &[0.1; 160]).await;
                seq += 1;
                tokio::select! {
                    message = io.until("cancel") => {
                        if let (Some(message), Some(tx)) = (message, cancelled_at.lock().unwrap().take()) {
                            let _ = tx.send((Instant::now(), message));
                        }
                        return;
                    }
                    () = sleep(Duration::from_millis(10)) => {}
                }
            }
        }
    })
}

#[tokio::test]
async fn a_cancel_token_ends_the_audio_and_sends_cancel_within_100_ms() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let peer = streaming_tts_peer(tx).await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![text_input(0)])
            .chain(stream::pending())
            .boxed();
        let cancel = CancelToken::new();
        let mut events = tts.run(input, cancel.clone());
        for _ in 0..3 {
            assert!(matches!(
                events.next().await,
                Some(Ok(Event {
                    kind: TtsOutput::Audio { .. },
                    ..
                }))
            ));
        }
        let cancelled = Instant::now();
        cancel.cancel();
        assert!(events.next().await.is_none());
        assert!(cancelled.elapsed() < HUNDRED_MS);
        let (received, message) = rx.await.unwrap();
        assert!(received - cancelled < HUNDRED_MS);
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 7}));
    })
    .await;
}

#[tokio::test]
async fn the_cancel_message_goes_out_even_if_the_stream_is_not_polled() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let peer = streaming_tts_peer(tx).await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![text_input(0)])
            .chain(stream::pending())
            .boxed();
        let cancel = CancelToken::new();
        let mut events = tts.run(input, cancel.clone());
        assert!(events.next().await.is_some());
        let cancelled = Instant::now();
        cancel.cancel();
        let (received, _) = rx.await.unwrap();
        assert!(received - cancelled < HUNDRED_MS);
        assert!(events.next().await.is_none());
    })
    .await;
}

#[tokio::test]
async fn a_cancel_input_ends_the_audio_and_is_forwarded() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let peer = streaming_tts_peer(tx).await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
        input_tx.unbounded_send(text_input(0)).unwrap();
        let mut events = tts.run(input_rx.boxed(), CancelToken::new());
        assert!(events.next().await.is_some());
        let cancelled = Instant::now();
        input_tx
            .unbounded_send(Event::new(
                TurnId(7),
                1,
                TtsInput::Cancel { turn_id: TurnId(7) },
            ))
            .unwrap();
        while let Some(event) = events.next().await {
            assert!(event.is_ok());
            assert!(cancelled.elapsed() < HUNDRED_MS);
        }
        assert!(cancelled.elapsed() < HUNDRED_MS);
        let (received, message) = rx.await.unwrap();
        assert!(received - cancelled < HUNDRED_MS);
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 7}));
    })
    .await;
}

#[tokio::test]
async fn the_transport_is_closed_after_a_cancel() {
    guarded(async {
        let (closed_tx, closed_rx) = oneshot::channel();
        let closed_tx = Arc::new(Mutex::new(Some(closed_tx)));
        let peer = WsPeer::spawn(move |n, mut io| {
            let closed_tx = closed_tx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 {
                    return;
                }
                io.until("cancel").await;
                let closed = Instant::now();
                while io.ws.next().await.is_some_and(|m| m.is_ok()) {}
                if let Some(tx) = closed_tx.lock().unwrap().take() {
                    let _ = tx.send(closed.elapsed());
                }
            }
        })
        .await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![text_input(0)])
            .chain(stream::pending())
            .boxed();
        let cancel = CancelToken::new();
        let mut events = tts.run(input, cancel.clone());
        assert!(
            timeout(Duration::from_millis(50), events.next())
                .await
                .is_err()
        );
        cancel.cancel();
        assert!(events.next().await.is_none());
        assert!(closed_rx.await.unwrap() < HUNDRED_MS);
    })
    .await;
}

#[tokio::test]
async fn the_socket_stays_open_after_a_cancel_until_the_peer_closes_it() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let peer = WsPeer::spawn(move |n, mut io| {
            let tx = tx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 || io.until("text").await.is_none() {
                    return;
                }
                let mut seq = 0;
                let cancelled = loop {
                    io.tts_audio(seq, &[0.1; 160]).await;
                    seq += 1;
                    tokio::select! {
                        message = io.until("cancel") => break message.is_some(),
                        () = sleep(Duration::from_millis(10)) => {}
                    }
                };
                let mut sent = true;
                for _ in 0..8 {
                    sent &= io
                        .ws
                        .send(Message::text(
                            json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": seq,
                                "kind": {"type": "audio", "audio":
                                    {"id": seq, "sample_rate": 16000, "samples": 0},
                                    "covers_text_range": [0, 1]}})
                            .to_string(),
                        ))
                        .await
                        .is_ok();
                    seq += 1;
                    sleep(Duration::from_millis(10)).await;
                }
                sent &= io.ws.close(None).await.is_ok();
                let mut clean = true;
                while let Some(message) = io.ws.next().await {
                    clean &= message.is_ok();
                }
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(cancelled && sent && clean);
                }
            }
        })
        .await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![text_input(0)])
            .chain(stream::pending())
            .boxed();
        let cancel = CancelToken::new();
        let mut events = tts.run(input, cancel.clone());
        assert!(events.next().await.is_some());
        let cancelled = Instant::now();
        cancel.cancel();
        while events.next().await.is_some() {}
        assert!(cancelled.elapsed() < HUNDRED_MS);
        assert!(
            rx.await.unwrap(),
            "the peer saw a reset instead of a clean close"
        );
    })
    .await;
}

#[tokio::test]
async fn a_peer_that_drops_the_connection_mid_turn_ends_the_run_with_an_error() {
    guarded(async {
        let peer = WsPeer::spawn(|n, mut io| async move {
            io.hello("tts", tts_caps()).await;
            if n == 0 {
                return;
            }
            io.until("text").await;
            io.tts_audio(0, &[0.1; 160]).await;
            drop(io);
        })
        .await;
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![text_input(0)])
            .chain(stream::pending())
            .boxed();
        let begun = Instant::now();
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        assert!(begun.elapsed() < Duration::from_secs(2));
        assert!(matches!(events.first(), Some(Ok(_))), "{events:?}");
        let message = backend_message(events.into_iter().last().unwrap());
        assert!(message.starts_with("adapter: "), "{message}");
    })
    .await;
}

#[tokio::test]
async fn a_peer_that_closes_cleanly_before_end_is_an_error() {
    guarded(async {
        let peer = WsPeer::spawn(|n, mut io| async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            let _ = io.ws.close(None).await;
        })
        .await;
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let events: Vec<_> = stt
            .run(stream::pending().boxed(), CancelToken::new())
            .collect()
            .await;
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("closed"), "{message}");
    })
    .await;
}

#[tokio::test]
async fn invalid_json_in_a_text_message_is_a_malformed_message_error() {
    guarded(async {
        let peer = WsPeer::spawn(|n, mut io| async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            let _ = io.ws.send(Message::text("not json")).await;
            io.until("never").await;
        })
        .await;
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let events: Vec<_> = stt
            .run(stream::pending().boxed(), CancelToken::new())
            .collect()
            .await;
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("malformed"), "{message}");
    })
    .await;
}

#[tokio::test]
async fn a_peer_that_never_answers_the_hello_times_out() {
    guarded(async {
        let peer = WsPeer::spawn(|_, mut io| async move {
            io.until("never").await;
        })
        .await;
        let begun = Instant::now();
        let message = backend_message(
            AdapterStt::start(peer.launch(), options())
                .await
                .map(|_| ()),
        );
        assert!(message.contains("timed out"), "{message}");
        assert!(begun.elapsed() >= Duration::from_millis(400));
        assert!(begun.elapsed() < Duration::from_secs(2));
    })
    .await;
}

#[tokio::test]
async fn a_refused_connection_is_a_backend_error() {
    guarded(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let launch = WebSocketLaunch::new(format!("ws://{addr}"));
        let message = backend_message(AdapterStt::start(launch, options()).await.map(|_| ()));
        assert!(message.starts_with("adapter: "), "{message}");
    })
    .await;
}

#[tokio::test]
async fn an_invalid_url_is_a_backend_error() {
    guarded(async {
        let launch = WebSocketLaunch::new("not a url");
        let message = backend_message(AdapterStt::start(launch, options()).await.map(|_| ()));
        assert!(message.starts_with("adapter: "), "{message}");
    })
    .await;
}

async fn silent_listener() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let held = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);
        }
    });
    (addr, held)
}

#[tokio::test]
async fn a_connect_that_gets_no_handshake_reply_times_out_at_connect_timeout() {
    guarded(async {
        let (addr, held) = silent_listener().await;
        let launch = WebSocketLaunch::new(format!("ws://{addr}"))
            .connect_timeout(Duration::from_millis(150));
        let begun = Instant::now();
        let message = backend_message(AdapterStt::start(launch, options()).await.map(|_| ()));
        assert!(message.contains("timed out"), "{message}");
        assert!(begun.elapsed() >= Duration::from_millis(150));
        assert!(begun.elapsed() < Duration::from_millis(350));
        held.abort();
    })
    .await;
}

struct SecondLaunchHangs {
    launches: AtomicUsize,
    real: String,
    silent: String,
}

impl Launch for SecondLaunchHangs {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>> {
        let url = if self.launches.fetch_add(1, Ordering::SeqCst) == 0 {
            self.real.clone()
        } else {
            self.silent.clone()
        };
        WebSocketLaunch::new(url)
            .connect_timeout(Duration::from_secs(10))
            .launch()
    }
}

#[tokio::test]
async fn a_cancel_while_connecting_ends_the_run_with_none_within_100_ms() {
    guarded(async {
        let (silent, held) = silent_listener().await;
        let peer = WsPeer::spawn(|n, mut io| async move {
            io.hello("stt", stt_caps()).await;
            if n > 0 {
                io.until("never").await;
            }
        })
        .await;
        let launcher = SecondLaunchHangs {
            launches: AtomicUsize::new(0),
            real: format!("ws://{}", peer.addr),
            silent: format!("ws://{silent}"),
        };
        let stt = AdapterStt::start(launcher, options()).await.unwrap();
        let cancel = CancelToken::new();
        let mut events = stt.run(stream::pending().boxed(), cancel.clone());
        let canceller = cancel.clone();
        tokio::spawn(async move {
            sleep(Duration::from_millis(20)).await;
            canceller.cancel();
        });
        let begun = Instant::now();
        assert!(events.next().await.is_none());
        assert!(begun.elapsed() < Duration::from_millis(120));
        held.abort();
    })
    .await;
}

#[tokio::test]
async fn a_peer_that_stops_reading_does_not_hold_up_a_cancel() {
    guarded(async {
        let peer = WsPeer::spawn(|n, mut io| async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            sleep(Duration::from_secs(60)).await;
            drop(io);
        })
        .await;
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let frames = stream::iter((0..64).map(|_| AudioFrame::new(vec![0.5; 1 << 22], 16_000)))
            .chain(stream::pending())
            .boxed();
        let cancel = CancelToken::new();
        let mut events = stt.run(frames, cancel.clone());
        let (cancelled_tx, cancelled_rx) = oneshot::channel();
        tokio::spawn(async move {
            sleep(Duration::from_millis(300)).await;
            cancel.cancel();
            let _ = cancelled_tx.send(Instant::now());
        });
        assert!(events.next().await.is_none());
        let returned = Instant::now();
        let cancelled = cancelled_rx.await.unwrap();
        assert!(returned.saturating_duration_since(cancelled) < HUNDRED_MS);
    })
    .await;
}

#[tokio::test]
async fn a_flood_of_audio_stalls_the_peer_until_the_stream_is_polled() {
    guarded(async {
        const FRAMES: u64 = 3000;
        const SAMPLES: usize = 4096;
        let sent = Arc::new(AtomicUsize::new(0));
        let peer = {
            let sent = sent.clone();
            WsPeer::spawn(move |n, mut io| {
                let sent = sent.clone();
                async move {
                    io.hello("tts", tts_caps()).await;
                    if n == 0 || io.until("flush").await.is_none() {
                        return;
                    }
                    for seq in 0..FRAMES {
                        io.tts_audio(seq, &[seq as f32; SAMPLES]).await;
                        sent.fetch_add(1, Ordering::SeqCst);
                    }
                    io.send(json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": FRAMES,
                        "kind": {"type": "done"}}))
                        .await;
                    io.until("end").await;
                    let _ = io.ws.close(None).await;
                }
            })
            .await
        };
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = tts_input(vec![TtsInput::Flush]);
        let mut events = tts.run(input, CancelToken::new());
        sleep(Duration::from_millis(600)).await;
        let stalled = sent.load(Ordering::SeqCst);
        assert!(
            stalled < FRAMES as usize,
            "the peer sent all {stalled} frames unpolled"
        );
        let mut next = 0;
        while let Some(event) = events.next().await {
            let event = event.unwrap();
            assert_eq!(event.seq, next);
            if let TtsOutput::Audio { frame, .. } = &event.kind {
                assert_eq!(frame.samples.len(), SAMPLES);
                assert_eq!(frame.samples[0], next as f32);
            }
            next += 1;
        }
        assert_eq!(next, FRAMES + 1);
    })
    .await;
}

fn mid_caps() -> Value {
    json!({"takes_text": true, "emits_text": true})
}

#[tokio::test]
async fn a_mid_run_sends_text_and_end_and_reads_the_events() {
    guarded(async {
        let (seen_tx, seen_rx) = oneshot::channel();
        let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
        let peer = WsPeer::spawn(move |n, mut io| {
            let seen_tx = seen_tx.clone();
            async move {
                io.hello("mid", mid_caps()).await;
                if n == 0 {
                    return;
                }
                let text = io.until("user_text").await;
                io.send(json!({"v": 1, "stage": "mid", "turn_id": 7, "seq": 0,
                    "kind": {"type": "text_delta", "text": "h\u{e9}"}}))
                    .await;
                io.send(json!({"v": 1, "stage": "mid", "turn_id": 7, "seq": 1,
                    "kind": {"type": "done", "input_tokens": 1, "output_tokens": 2}}))
                    .await;
                let end = io.until("end").await;
                if let Some(tx) = seen_tx.lock().unwrap().take() {
                    let _ = tx.send((text, end));
                }
                let _ = io.ws.close(None).await;
            }
        })
        .await;
        let mid = AdapterMid::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![Event::new(
            TurnId(7),
            0,
            MidInput::UserText {
                kind: TextKind::Final,
                text: "a\"b".into(),
                speculative: false,
            },
        )])
        .boxed();
        let events: Vec<_> = mid.run(input, CancelToken::new()).collect().await;
        assert_eq!(
            events,
            vec![
                Ok(Event::new(
                    TurnId(7),
                    0,
                    MidOutput::TextDelta {
                        text: "h\u{e9}".into()
                    }
                )),
                Ok(Event::new(
                    TurnId(7),
                    1,
                    MidOutput::Done {
                        usage: Usage::new(1, 2)
                    }
                )),
            ]
        );
        let (text, end) = seen_rx.await.unwrap();
        assert_eq!(
            text.unwrap(),
            json!({"v": 1, "type": "user_text", "turn_id": 7, "seq": 0,
                "text_kind": "final", "text": "a\"b", "speculative": false})
        );
        assert_eq!(end.unwrap(), json!({"v": 1, "type": "end"}));
    })
    .await;
}

fn audio_line_of(samples: u64) -> Message {
    Message::text(
        json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": 0, "kind": {
            "type": "audio",
            "audio": {"id": 0, "sample_rate": 16000, "samples": samples},
            "covers_text_range": [0, 1]
        }})
        .to_string(),
    )
}

fn done_line() -> String {
    json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": 1, "kind": {"type": "done"}}).to_string()
}

/// A TTS run against a peer that answers the flush with `messages` and then
/// leaves the connection open.
async fn tts_run_answered_with(messages: Vec<Message>) -> Vec<Result<Event<TtsOutput>, Error>> {
    let peer = WsPeer::spawn(move |n, mut io| {
        let messages = messages.clone();
        async move {
            io.hello("tts", tts_caps()).await;
            if n == 0 {
                return;
            }
            io.until("flush").await;
            for message in messages {
                let _ = io.ws.send(message).await;
            }
            io.until("never").await;
        }
    })
    .await;
    let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
    let input = tts_input(vec![TtsInput::Flush])
        .chain(stream::pending())
        .boxed();
    let mut events = tts.run(input, CancelToken::new());
    let mut seen = Vec::new();
    while let Some(event) = events.next().await {
        let done = matches!(&event, Ok(event) if event.kind == TtsOutput::Done);
        seen.push(event);
        if done {
            break;
        }
    }
    seen
}

async fn assert_malformed(case: &str, messages: Vec<Message>, delivered: usize) {
    let mut events = tts_run_answered_with(messages).await;
    assert_eq!(events.len(), delivered + 1, "{case}: {events:?}");
    let message = backend_message(events.pop().unwrap());
    assert!(
        message.starts_with("adapter: malformed message"),
        "{case}: {message}"
    );
}

#[tokio::test]
async fn samples_must_be_one_binary_message_of_four_bytes_a_sample() {
    guarded(async {
        let padded_done = format!("{:67}", done_line());
        let cases: Vec<(&str, u64, Vec<Message>)> = vec![
            (
                "a text in place of them",
                17,
                vec![Message::text(padded_done)],
            ),
            ("a short text", 2, vec![Message::text("ABCDEFG")]),
            (
                "a text of the right length",
                2,
                vec![Message::text("ABCDEFGH")],
            ),
            (
                "two halves",
                2,
                vec![Message::binary(vec![0; 4]), Message::binary(vec![0; 4])],
            ),
            ("one byte short", 2, vec![Message::binary(vec![0; 7])]),
            ("one byte over", 2, vec![Message::binary(vec![0; 9])]),
            (
                "an empty one first",
                2,
                vec![Message::binary(Vec::new()), Message::binary(vec![0; 8])],
            ),
        ];
        for (case, samples, rest) in cases {
            let messages = std::iter::once(audio_line_of(samples))
                .chain(rest)
                .collect();
            assert_malformed(case, messages, 0).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_line_must_be_one_text_message() {
    guarded(async {
        let done = done_line();
        let audio = [audio_line_of(1), Message::binary(vec![0; 4])];
        assert_malformed(
            "a binary line",
            vec![Message::binary(format!("{done}\n").into_bytes())],
            0,
        )
        .await;
        assert_malformed(
            "a binary line with no newline",
            vec![Message::binary(done.clone().into_bytes())],
            0,
        )
        .await;
        assert_malformed(
            "a newline after the line",
            vec![Message::text(format!("{done}\n"))],
            0,
        )
        .await;
        assert_malformed(
            "two lines in one message",
            vec![Message::text(format!("{done}\n{done}"))],
            0,
        )
        .await;
        let mut stray = audio.to_vec();
        stray.push(Message::binary(vec![0; 4]));
        assert_malformed("a second binary after the samples", stray, 1).await;
        assert_malformed(
            "an empty binary after a frame of zero samples",
            vec![
                audio_line_of(0),
                Message::binary(Vec::new()),
                Message::text(done),
            ],
            1,
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn well_formed_frames_of_zero_and_one_sample_are_accepted() {
    guarded(async {
        for (samples, rest) in [(0, vec![]), (1, vec![Message::binary(vec![0; 4])])] {
            let messages = std::iter::once(audio_line_of(samples))
                .chain(rest)
                .chain([Message::text(done_line())])
                .collect();
            let events = tts_run_answered_with(messages).await;
            assert_eq!(events.len(), 2, "{events:?}");
            assert!(events.iter().all(Result::is_ok), "{events:?}");
        }
    })
    .await;
}
