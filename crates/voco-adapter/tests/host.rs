#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream::BoxStream;
use futures::{SinkExt, StreamExt, stream};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use voco_adapter::{
    AdapterMid, AdapterOptions, AdapterStt, AdapterTts, HostOptions, WebSocketHost, WebSocketLaunch,
};
use voco_core::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput,
    MidOutput, SpecId, Stt, SttEvent, TextKind, Tts, TtsInput, TtsOutput, TurnId, Usage,
};

const GUARD: Duration = Duration::from_secs(30);
const HUNDRED_MS: Duration = Duration::from_millis(100);

async fn guarded<F: std::future::Future>(body: F) -> F::Output {
    timeout(GUARD, body).await.expect("the test must not hang")
}

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(Duration::from_secs(2))
        .exit_grace(Duration::from_millis(50))
}

#[derive(Default)]
struct Probe {
    dropped: AtomicBool,
    cancelled: AtomicBool,
    frames: Mutex<Vec<AudioFrame>>,
}

struct Guard(Arc<Probe>, CancelToken);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0
            .cancelled
            .store(self.1.is_cancelled(), Ordering::SeqCst);
        self.0.dropped.store(true, Ordering::SeqCst);
    }
}

#[derive(Clone, Default)]
struct Fake {
    probe: Arc<Probe>,
    hold: bool,
    fail: bool,
}

impl Fake {
    fn holding() -> Self {
        Self {
            hold: true,
            ..Self::default()
        }
    }

    fn finish<T: Send + 'static>(
        &self,
        events: BoxStream<'static, Result<Event<T>, Error>>,
        cancel: CancelToken,
    ) -> EventStream<T> {
        let guard = Guard(self.probe.clone(), cancel);
        let tail = if self.hold {
            stream::pending().boxed()
        } else {
            stream::empty().boxed()
        };
        let fail = self.fail;
        events
            .chain(tail)
            .chain(stream::iter(
                fail.then(|| Err(Error::Backend("boom".into()))),
            ))
            .inspect(move |_| {
                let _ = &guard;
            })
            .boxed()
    }

    async fn wait_dropped(&self) -> Duration {
        let start = Instant::now();
        while !self.probe.dropped.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(2)).await;
        }
        start.elapsed()
    }
}

impl Stt for Fake {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(vec![16000])
    }

    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        let probe = self.probe.clone();
        let heard = audio
            .map(move |frame| {
                let len = frame.samples.len();
                probe.frames.lock().unwrap().push(frame);
                len
            })
            .enumerate()
            .map(|(i, len)| {
                Ok(Event::new(
                    TurnId(1),
                    i as u64,
                    SttEvent::Partial {
                        text: format!("{len} samples"),
                        stable_prefix_len: 0,
                    },
                ))
            })
            .boxed();
        self.finish(heard, cancel)
    }
}

impl Tts for Fake {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_text(true)
            .emits_audio(true)
            .sample_rates(vec![16000])
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        let events = input
            .filter_map(|event| async move {
                let kind = match event.kind {
                    TtsInput::Text { delta } => TtsOutput::Audio {
                        frame: AudioFrame::new(
                            delta.bytes().map(|b| f32::from(b) / 4.0).collect(),
                            16000,
                        ),
                        covers_text_range: 0..delta.len(),
                    },
                    TtsInput::Flush => TtsOutput::Done,
                    _ => return None,
                };
                Some(Ok(Event::new(event.turn_id, event.seq, kind)))
            })
            .boxed();
        self.finish(events, cancel)
    }
}

impl Mid for Fake {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let events =
            input
                .flat_map(|event| {
                    let MidInput::UserText {
                        kind: TextKind::Final,
                        text,
                        ..
                    } = event.kind
                    else {
                        return stream::empty().boxed();
                    };
                    let reply = [
                        MidOutput::TextDelta {
                            text: format!("echo: {text}"),
                        },
                        MidOutput::Done {
                            usage: Usage::new(2, 3),
                        },
                    ];
                    stream::iter(reply.into_iter().zip(0..).map(move |(kind, i)| {
                        Ok(Event::new(event.turn_id, event.seq * 10 + i, kind))
                    }))
                    .boxed()
                })
                .boxed();
        self.finish(events, cancel)
    }
}

fn url(host: &WebSocketHost) -> String {
    format!("ws://{}", host.local_addr())
}

fn launch(host: &WebSocketHost) -> WebSocketLaunch {
    WebSocketLaunch::new(url(host))
}

const LOOPBACK: &str = "127.0.0.1:0";

fn frames(count: usize) -> BoxStream<'static, AudioFrame> {
    stream::iter((0..count).map(|i| AudioFrame::new(vec![0.5; i], 16000))).boxed()
}

fn tts_input(items: Vec<TtsInput>) -> BoxStream<'static, Event<TtsInput>> {
    stream::iter(
        items
            .into_iter()
            .zip(0..)
            .map(|(kind, seq)| Event::new(TurnId(7), seq, kind)),
    )
    .boxed()
}

fn mid_input(items: Vec<MidInput>) -> BoxStream<'static, Event<MidInput>> {
    stream::iter(
        items
            .into_iter()
            .zip(0..)
            .map(|(kind, seq)| Event::new(TurnId(7), seq, kind)),
    )
    .boxed()
}

fn final_text(text: &str) -> MidInput {
    MidInput::UserText {
        kind: TextKind::Final,
        text: text.into(),
        speculative: false,
    }
}

struct Raw {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Raw {
    async fn connect(addr: SocketAddr) -> Result<Self, ()> {
        let (ws, _) = connect_async(format!("ws://{addr}"))
            .await
            .map_err(|_| ())?;
        Ok(Self { ws })
    }

    async fn send(&mut self, message: Value) {
        self.ws
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    async fn recv(&mut self) -> Option<Value> {
        loop {
            match self.ws.next().await?.ok()? {
                Message::Text(text) => return Some(serde_json::from_str(text.as_str()).unwrap()),
                Message::Close(_) => return None,
                _ => {}
            }
        }
    }

    async fn hello(&mut self, role: &str) -> Value {
        self.send(json!({"v": 1, "type": "hello", "role": role}))
            .await;
        self.recv().await.expect("the host answers the hello")
    }

    async fn ready(addr: SocketAddr, role: &str) -> Self {
        let mut raw = Self::connect(addr).await.expect("the host admits it");
        raw.hello(role).await;
        raw
    }
}

#[test]
fn options_have_defaults_and_setters() {
    let defaults = HostOptions::default();
    assert_eq!(defaults.max_connections, 16);
    assert_eq!(defaults.handshake_timeout, Duration::from_secs(5));
    let set = defaults
        .max_connections(3)
        .handshake_timeout(Duration::from_millis(9));
    assert_eq!(set.max_connections, 3);
    assert_eq!(set.handshake_timeout, Duration::from_millis(9));
}

#[tokio::test]
async fn an_stt_turn_completes_and_audio_arrives_bit_for_bit() {
    guarded(async {
        let fake = Fake::default();
        let host = WebSocketHost::stt(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let stt = AdapterStt::start(launch(&host), options()).await.unwrap();
        assert_eq!(stt.capabilities(), Stt::capabilities(&fake));
        let events: Vec<_> = stt.run(frames(4), CancelToken::new()).collect().await;
        let texts: Vec<_> = events
            .into_iter()
            .map(|e| match e.unwrap().kind {
                SttEvent::Partial { text, .. } => text,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(texts, ["0 samples", "1 samples", "2 samples", "3 samples"]);
        let seen = fake.probe.frames.lock().unwrap().clone();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[0].samples.len(), 0);
        assert_eq!(seen[3].samples, vec![0.5; 3]);
        assert_eq!(seen[3].sample_rate, 16000);
    })
    .await;
}

#[tokio::test]
async fn a_tts_turn_completes_with_audio_and_done() {
    guarded(async {
        let host = WebSocketHost::tts(LOOPBACK, Fake::default(), HostOptions::default())
            .await
            .unwrap();
        let tts = AdapterTts::start(launch(&host), options()).await.unwrap();
        let input = tts_input(vec![TtsInput::Text { delta: "ab".into() }, TtsInput::Flush]);
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        let events: Vec<_> = events.into_iter().map(Result::unwrap).collect();
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0].kind,
            TtsOutput::Audio {
                frame: AudioFrame::new(vec![24.25, 24.5], 16000),
                covers_text_range: 0..2,
            }
        );
        assert_eq!(events[1].kind, TtsOutput::Done);
        assert_eq!((events[1].turn_id, events[1].seq), (TurnId(7), 1));
    })
    .await;
}

#[tokio::test]
async fn a_mid_turn_completes() {
    guarded(async {
        let host = WebSocketHost::mid(LOOPBACK, Fake::default(), HostOptions::default())
            .await
            .unwrap();
        let mid = AdapterMid::start(launch(&host), options()).await.unwrap();
        let input = mid_input(vec![final_text("hi there")]);
        let events: Vec<_> = mid.run(input, CancelToken::new()).collect().await;
        let kinds: Vec<_> = events.into_iter().map(|e| e.unwrap().kind).collect();
        assert_eq!(
            kinds,
            [
                MidOutput::TextDelta {
                    text: "echo: hi there".into()
                },
                MidOutput::Done {
                    usage: Usage::new(2, 3)
                },
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_cancel_by_token_ends_the_hosted_run_in_under_100_ms() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::stt(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let stt = AdapterStt::start(launch(&host), options()).await.unwrap();
        let cancel = CancelToken::new();
        let mut events = stt.run(frames(2), cancel.clone());
        assert!(events.next().await.unwrap().is_ok());
        cancel.cancel();
        assert!(fake.wait_dropped().await < HUNDRED_MS);
        assert!(events.next().await.is_none());
        assert!(fake.probe.cancelled.load(Ordering::SeqCst));
    })
    .await;
}

#[tokio::test]
async fn a_mid_cancel_message_ends_the_hosted_run() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::mid(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let mid = AdapterMid::start(launch(&host), options()).await.unwrap();
        let input = mid_input(vec![
            final_text("hi"),
            MidInput::Cancel(CancelTarget::Spec(SpecId(3))),
        ]);
        let mut events = mid.run(input, CancelToken::new());
        while events.next().await.is_some() {}
        assert!(fake.wait_dropped().await < HUNDRED_MS);
        assert!(fake.probe.cancelled.load(Ordering::SeqCst));
    })
    .await;
}

#[tokio::test]
async fn a_tts_cancel_input_ends_the_hosted_run() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::tts(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let tts = AdapterTts::start(launch(&host), options()).await.unwrap();
        let input = tts_input(vec![
            TtsInput::Text { delta: "a".into() },
            TtsInput::Cancel { turn_id: TurnId(7) },
        ]);
        let mut events = tts.run(input, CancelToken::new());
        while events.next().await.is_some() {}
        assert!(fake.wait_dropped().await < HUNDRED_MS);
        assert!(fake.probe.cancelled.load(Ordering::SeqCst));
    })
    .await;
}

#[tokio::test]
async fn a_peer_that_vanishes_without_a_close_ends_the_run() {
    guarded(async {
        let fake = Fake::holding();
        let options = HostOptions::default().max_connections(1);
        let host = WebSocketHost::stt(LOOPBACK, fake.clone(), options)
            .await
            .unwrap();
        let raw = Raw::ready(host.local_addr(), "stt").await;
        drop(raw);
        assert!(fake.wait_dropped().await < Duration::from_secs(2));
        assert!(fake.probe.cancelled.load(Ordering::SeqCst));
        loop {
            if Raw::connect(host.local_addr()).await.is_ok() {
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_malformed_message_is_answered_with_an_error_and_ends_the_run() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::stt(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let mut raw = Raw::ready(host.local_addr(), "stt").await;
        raw.ws.send(Message::text("not json")).await.unwrap();
        let error = raw.recv().await.expect("an error line");
        assert_eq!(error["type"], "error");
        assert!(error["message"].as_str().unwrap().contains("malformed"));
        assert!(raw.recv().await.is_none());
        fake.wait_dropped().await;
        assert!(fake.probe.cancelled.load(Ordering::SeqCst));
    })
    .await;
}

#[tokio::test]
async fn a_backend_error_fails_the_run() {
    guarded(async {
        let fake = Fake {
            fail: true,
            ..Fake::default()
        };
        let host = WebSocketHost::stt(LOOPBACK, fake, HostOptions::default())
            .await
            .unwrap();
        let stt = AdapterStt::start(launch(&host), options()).await.unwrap();
        let events: Vec<_> = stt.run(frames(1), CancelToken::new()).collect().await;
        let Err(Error::Backend(message)) = events.last().unwrap() else {
            panic!("expected a backend error, got {events:?}");
        };
        assert!(message.contains("boom"), "{message}");
    })
    .await;
}

#[tokio::test]
async fn a_hello_for_another_role_is_refused() {
    guarded(async {
        let host = WebSocketHost::stt(LOOPBACK, Fake::default(), HostOptions::default())
            .await
            .unwrap();
        let mut raw = Raw::connect(host.local_addr()).await.unwrap();
        let answer = raw.hello("tts").await;
        assert_eq!(answer["type"], "error");
        let message = answer["message"].as_str().unwrap();
        assert!(
            message.contains("stt") && message.contains("tts"),
            "{message}"
        );
        assert!(raw.recv().await.is_none());

        let refused = AdapterTts::start(launch(&host), options()).await;
        match refused {
            Err(Error::Backend(message)) => assert!(message.contains("stt"), "{message}"),
            other => panic!("expected a refusal, got {:?}", other.err()),
        }
    })
    .await;
}

#[tokio::test]
async fn connections_are_bounded_by_max_connections() {
    guarded(async {
        let options = HostOptions::default().max_connections(2);
        let host = WebSocketHost::stt(LOOPBACK, Fake::default(), options)
            .await
            .unwrap();
        let addr = host.local_addr();
        let first = Raw::ready(addr, "stt").await;
        let second = Raw::ready(addr, "stt").await;
        assert!(
            Raw::connect(addr).await.is_err(),
            "the third is over the limit"
        );
        assert!(Raw::connect(addr).await.is_err(), "and so is the fourth");
        drop(first);
        loop {
            if let Ok(third) = Raw::connect(addr).await {
                drop(third);
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
        drop(second);
    })
    .await;
}

#[tokio::test]
async fn a_host_with_no_room_admits_nobody() {
    guarded(async {
        let options = HostOptions::default().max_connections(0);
        let host = WebSocketHost::stt(LOOPBACK, Fake::default(), options)
            .await
            .unwrap();
        assert!(Raw::connect(host.local_addr()).await.is_err());
    })
    .await;
}

#[tokio::test]
async fn a_silent_connection_is_dropped_after_the_handshake_timeout() {
    guarded(async {
        let options = HostOptions::default()
            .max_connections(1)
            .handshake_timeout(Duration::from_millis(100));
        let host = WebSocketHost::stt(LOOPBACK, Fake::default(), options)
            .await
            .unwrap();
        let mut silent = Raw::connect(host.local_addr()).await.unwrap();
        let start = Instant::now();
        assert!(silent.recv().await.is_none());
        let waited = start.elapsed();
        assert!(waited >= Duration::from_millis(90), "{waited:?}");
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        loop {
            if Raw::connect(host.local_addr()).await.is_ok() {
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn dropping_the_host_ends_its_runs_and_stops_accepting() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::stt(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let addr = host.local_addr();
        let _raw = Raw::ready(addr, "stt").await;
        drop(host);
        assert!(fake.wait_dropped().await < Duration::from_secs(2));
        loop {
            if Raw::connect(addr).await.is_err() {
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_text_line_over_the_one_mib_child_limit_is_accepted() {
    guarded(async {
        let host = WebSocketHost::tts(LOOPBACK, Fake::default(), HostOptions::default())
            .await
            .unwrap();
        let tts = AdapterTts::start(launch(&host), options()).await.unwrap();
        let delta = "a".repeat((1 << 20) + 1);
        let input = tts_input(vec![TtsInput::Text { delta }, TtsInput::Flush]);
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        let TtsOutput::Audio { frame, .. } = &events[0].as_ref().unwrap().kind else {
            panic!("expected audio, got {events:?}");
        };
        assert_eq!(frame.samples.len(), (1 << 20) + 1);
        assert_eq!(events.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_message_after_end_fails_the_run() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::tts(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let mut raw = Raw::ready(host.local_addr(), "tts").await;
        raw.send(json!({"v": 1, "type": "end"})).await;
        raw.send(json!({"v": 1, "type": "flush", "turn_id": 1, "seq": 0}))
            .await;
        let error = raw.recv().await.expect("an error line");
        assert_eq!(error["type"], "error");
        assert!(error["message"].as_str().unwrap().contains("after end"));
        fake.wait_dropped().await;
    })
    .await;
}

#[tokio::test]
async fn a_clean_close_before_end_ends_the_run() {
    guarded(async {
        let fake = Fake::holding();
        let host = WebSocketHost::stt(LOOPBACK, fake.clone(), HostOptions::default())
            .await
            .unwrap();
        let mut raw = Raw::ready(host.local_addr(), "stt").await;
        raw.ws.close(None).await.unwrap();
        assert!(fake.wait_dropped().await < Duration::from_secs(2));
        assert!(fake.probe.cancelled.load(Ordering::SeqCst));
    })
    .await;
}

async fn wait_for_a_free_slot(addr: SocketAddr) {
    timeout(Duration::from_secs(2), async {
        while Raw::connect(addr).await.is_err() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the slot is freed");
}

async fn one_slot_holding_mid() -> (Fake, WebSocketHost) {
    let fake = Fake::holding();
    let options = HostOptions::default().max_connections(1);
    let host = WebSocketHost::mid(LOOPBACK, fake.clone(), options)
        .await
        .unwrap();
    (fake, host)
}

async fn assert_the_run_ended(fake: &Fake, host: &WebSocketHost) {
    timeout(Duration::from_secs(2), fake.wait_dropped())
        .await
        .expect("the run is dropped");
    assert!(fake.probe.cancelled.load(Ordering::SeqCst));
    wait_for_a_free_slot(host.local_addr()).await;
}

#[tokio::test]
async fn a_close_after_end_is_answered_and_ends_a_quiet_run() {
    guarded(async {
        let (fake, host) = one_slot_holding_mid().await;
        let mut raw = Raw::ready(host.local_addr(), "mid").await;
        raw.send(json!({"v": 1, "type": "end"})).await;
        raw.ws.close(None).await.unwrap();
        let answer = timeout(Duration::from_secs(2), raw.ws.next())
            .await
            .expect("the close is answered");
        assert!(matches!(answer, Some(Ok(Message::Close(_)))), "{answer:?}");
        let after = timeout(Duration::from_secs(2), raw.ws.next())
            .await
            .expect("the connection is closed");
        assert!(after.is_none(), "{after:?}");
        assert_the_run_ended(&fake, &host).await;
    })
    .await;
}

#[tokio::test]
async fn an_adapter_stream_dropped_after_its_input_ended_ends_the_hosted_run() {
    guarded(async {
        let (fake, host) = one_slot_holding_mid().await;
        let mid = start_when_free(&fake, &host, options()).await;
        let mut events = mid.run(stream::empty().boxed(), CancelToken::new());
        assert!(timeout(HUNDRED_MS * 3, events.next()).await.is_err());
        drop(events);
        assert_the_run_ended(&fake, &host).await;
    })
    .await;
}

#[tokio::test]
async fn an_adapter_reply_timeout_after_end_ends_the_hosted_run() {
    guarded(async {
        let (fake, host) = one_slot_holding_mid().await;
        let mid = start_when_free(&fake, &host, options().reply_timeout(HUNDRED_MS * 3)).await;
        let events: Vec<_> = mid
            .run(stream::empty().boxed(), CancelToken::new())
            .collect()
            .await;
        assert!(
            matches!(&events[..], [Err(Error::Backend(m))] if m.contains("timed out")),
            "{events:?}"
        );
        assert_the_run_ended(&fake, &host).await;
    })
    .await;
}

/// Starts an adapter on a one-slot host and waits until the backend run of
/// its capability probe is over, so that the probe's marks can be cleared.
async fn start_when_free(fake: &Fake, host: &WebSocketHost, options: AdapterOptions) -> AdapterMid {
    let mid = AdapterMid::start(launch(host), options).await.unwrap();
    fake.wait_dropped().await;
    wait_for_a_free_slot(host.local_addr()).await;
    sleep(HUNDRED_MS).await;
    fake.probe.dropped.store(false, Ordering::SeqCst);
    fake.probe.cancelled.store(false, Ordering::SeqCst);
    mid
}

/// Answers only after its input has ended, one delta every 100 ms.
struct Late;

impl Mid for Late {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        _: CancelToken,
    ) -> EventStream<MidOutput> {
        let replies = stream::iter(0..3).then(|seq| async move {
            sleep(HUNDRED_MS).await;
            Ok(Event::new(
                TurnId(1),
                seq,
                MidOutput::TextDelta { text: "x".into() },
            ))
        });
        stream::once(input.count())
            .filter_map(|_| async { None })
            .chain(replies)
            .boxed()
    }
}

#[tokio::test]
async fn a_peer_that_sends_end_and_stays_open_gets_all_the_output() {
    guarded(async {
        let host = WebSocketHost::mid(LOOPBACK, Late, HostOptions::default())
            .await
            .unwrap();
        let mut raw = Raw::ready(host.local_addr(), "mid").await;
        raw.send(json!({"v": 1, "type": "end"})).await;
        for seq in 0..3 {
            let event = raw.recv().await.expect("an event");
            assert_eq!(event["seq"], seq);
        }
        assert!(raw.recv().await.is_none());
    })
    .await;
}

#[tokio::test]
async fn a_peer_that_frames_a_message_wrongly_is_answered_with_an_error() {
    guarded(async {
        let audio = json!({"v": 1, "type": "audio",
            "audio": {"id": 0, "sample_rate": 16000, "samples": 2}})
        .to_string();
        let cases = [
            vec![Message::text(audio.clone()), Message::text("ABCDEFG")],
            vec![Message::text(audio.clone()), Message::binary(vec![0; 4])],
            vec![Message::binary(
                format!("{}\n", json!({"v": 1, "type": "end"})).into_bytes(),
            )],
        ];
        for messages in cases {
            let fake = Fake::holding();
            let host = WebSocketHost::stt(LOOPBACK, fake.clone(), HostOptions::default())
                .await
                .unwrap();
            let mut raw = Raw::ready(host.local_addr(), "stt").await;
            for message in messages.clone() {
                raw.ws.send(message).await.unwrap();
            }
            let error = timeout(Duration::from_secs(2), raw.recv())
                .await
                .unwrap_or_else(|_| panic!("no answer to {messages:?}"))
                .expect("an error line");
            assert_eq!(error["type"], "error");
            let text = error["message"].as_str().unwrap();
            assert!(text.contains("malformed"), "{messages:?}: {text}");
            fake.wait_dropped().await;
        }
    })
    .await;
}
