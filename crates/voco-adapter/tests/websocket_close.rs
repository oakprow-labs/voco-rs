#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::future::{Future, pending};
use std::net::SocketAddr;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use futures::stream::{self, BoxStream};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::Frame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::{Data, OpCode};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, accept_async, connect_async};
use voco_adapter::{
    AdapterMid, AdapterOptions, AdapterStt, AdapterTts, HostOptions, WebSocketHost, WebSocketLaunch,
};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput,
    Stt, SttEvent, Tts, TtsInput, TtsOutput,
};

const AT_ONCE: Duration = Duration::from_secs(2);
const NEVER: Duration = Duration::from_secs(60);

async fn at_once<F: Future>(case: &str, body: F) -> F::Output {
    timeout(AT_ONCE, body)
        .await
        .unwrap_or_else(|_| panic!("{case}: still waiting after a Close"))
}

#[derive(Clone, Copy, Debug)]
enum Role {
    Stt,
    Tts,
    Mid,
}

const ROLES: [Role; 3] = [Role::Stt, Role::Tts, Role::Mid];

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Stt => "stt",
            Self::Tts => "tts",
            Self::Mid => "mid",
        }
    }
}

fn audio_event(role: Role, samples: usize) -> Message {
    let line = json!({"v": 1, "stage": role.name(), "turn_id": 0, "seq": 0, "kind": {
        "type": "audio",
        "audio": {"id": 0, "sample_rate": 16000, "samples": samples},
        "covers_text_range": [0, 1]
    }});
    Message::text(line.to_string())
}

fn whole_event(role: Role) -> Message {
    let kind = match role {
        Role::Stt => json!({"type": "speech_started"}),
        Role::Tts => json!({"type": "done"}),
        Role::Mid => json!({"type": "text_delta", "text": "a"}),
    };
    let line = json!({"v": 1, "stage": role.name(), "turn_id": 0, "seq": 0, "kind": kind});
    Message::text(line.to_string())
}

fn first_fragment(bytes: usize) -> Message {
    Message::Frame(Frame::message(
        vec![0u8; bytes],
        OpCode::Data(Data::Binary),
        false,
    ))
}

async fn text_of<S>(ws: &mut WebSocketStream<S>) -> Value
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    loop {
        if let Message::Text(text) = ws.next().await.unwrap().unwrap() {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

#[derive(Clone)]
struct Script {
    role: Role,
    hello: bool,
    wait_for_end: bool,
    messages: Vec<Message>,
}

async fn closing_peer(script: Script, probes: usize) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut seen = 0;
        while let Ok((stream, _)) = listener.accept().await {
            let script = script.clone();
            let probe = seen < probes;
            seen += 1;
            tokio::spawn(async move {
                let mut ws = accept_async(stream).await.unwrap();
                text_of(&mut ws).await;
                let name = script.role.name();
                if probe || script.hello {
                    let reply = json!({"v": 1, "type": "hello", "role": name, "capabilities": {}});
                    ws.send(Message::text(reply.to_string())).await.unwrap();
                }
                if !probe {
                    if script.wait_for_end {
                        while text_of(&mut ws).await["type"] != "end" {}
                    }
                    for message in script.messages {
                        ws.send(message).await.unwrap();
                    }
                    ws.send(Message::Close(None)).await.unwrap();
                }
                pending::<()>().await;
                drop(ws);
            });
        }
    });
    addr
}

fn launch(addr: SocketAddr) -> WebSocketLaunch {
    WebSocketLaunch::new(format!("ws://{addr}"))
}

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(NEVER)
        .exit_grace(Duration::from_millis(50))
}

fn input<T: Send + 'static>(open: bool) -> BoxStream<'static, T> {
    if open {
        stream::pending().boxed()
    } else {
        stream::empty().boxed()
    }
}

async fn errors_of<T>(events: EventStream<T>) -> Vec<String> {
    events
        .filter_map(|item| async move { item.err().map(|e| e.to_string()) })
        .collect()
        .await
}

async fn run_errors(case: &str, script: Script, open: bool) -> Vec<String> {
    let role = script.role;
    let addr = closing_peer(script, 1).await;
    at_once(case, async {
        let cancel = CancelToken::new();
        match role {
            Role::Stt => {
                let stt = AdapterStt::start(launch(addr), options()).await.unwrap();
                errors_of(stt.run(input(open), cancel)).await
            }
            Role::Tts => {
                let tts = AdapterTts::start(launch(addr), options()).await.unwrap();
                errors_of(tts.run(input(open), cancel)).await
            }
            Role::Mid => {
                let mid = AdapterMid::start(launch(addr), options()).await.unwrap();
                errors_of(mid.run(input(open), cancel)).await
            }
        }
    })
    .await
}

async fn assert_run_fails(name: &str, expected: &str, messages: impl Fn(Role) -> Vec<Message>) {
    for role in ROLES {
        let case = format!("{name}, {role:?}");
        let script = Script {
            role,
            hello: true,
            wait_for_end: false,
            messages: messages(role),
        };
        let errors = run_errors(&case, script, true).await;
        assert_eq!(errors.len(), 1, "{case}: {errors:?}");
        assert!(errors[0].contains(expected), "{case}: {errors:?}");
    }
}

#[tokio::test]
async fn a_close_after_an_audio_line_with_no_samples_ends_the_run_at_once() {
    assert_run_fails(
        "no samples",
        "closed its output inside an audio frame",
        |role| vec![audio_event(role, 4)],
    )
    .await;
}

#[tokio::test]
async fn a_close_inside_the_samples_message_ends_the_run_at_once() {
    assert_run_fails(
        "half a samples message",
        "closed its output inside an audio frame",
        |role| vec![audio_event(role, 4), first_fragment(8)],
    )
    .await;
}

#[tokio::test]
async fn a_close_between_messages_ends_the_run_at_once() {
    let early = "closed its output before the end of the run";
    assert_run_fails("after the hello", early, |_| Vec::new()).await;
    assert_run_fails("after an event", early, |role| vec![whole_event(role)]).await;
}

#[tokio::test]
async fn a_close_after_end_ends_the_run_at_once_with_no_error() {
    for role in ROLES {
        let script = Script {
            role,
            hello: true,
            wait_for_end: true,
            messages: Vec::new(),
        };
        let errors = run_errors(&format!("after end, {role:?}"), script, false).await;
        assert_eq!(errors, Vec::<String>::new(), "{role:?}");
    }
}

#[tokio::test]
async fn a_close_instead_of_the_hello_fails_the_start_at_once() {
    for role in ROLES {
        let script = Script {
            role,
            hello: false,
            wait_for_end: false,
            messages: Vec::new(),
        };
        let addr = closing_peer(script, 0).await;
        let started: Result<(), Error> = at_once(&format!("no hello, {role:?}"), async {
            match role {
                Role::Stt => AdapterStt::start(launch(addr), options()).await.map(drop),
                Role::Tts => AdapterTts::start(launch(addr), options()).await.map(drop),
                Role::Mid => AdapterMid::start(launch(addr), options()).await.map(drop),
            }
        })
        .await;
        let error = started.unwrap_err().to_string();
        assert!(
            error.contains("closed its output during the handshake"),
            "{role:?}: {error}"
        );
    }
}

#[derive(Clone)]
struct Held(mpsc::UnboundedSender<oneshot::Receiver<()>>);

impl Held {
    fn run<T: Send + 'static>(&self) -> EventStream<T> {
        let (alive, dropped) = oneshot::channel::<()>();
        self.0.send(dropped).unwrap();
        stream::poll_fn(move |_| {
            let _ = &alive;
            Poll::Pending
        })
        .boxed()
    }
}

impl Stt for Held {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn run(&self, _: BoxStream<'static, AudioFrame>, _: CancelToken) -> EventStream<SttEvent> {
        self.run()
    }
}

impl Tts for Held {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn run(
        &self,
        _: BoxStream<'static, Event<TtsInput>>,
        _: CancelToken,
    ) -> EventStream<TtsOutput> {
        self.run()
    }
}

impl Mid for Held {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn run(
        &self,
        _: BoxStream<'static, Event<MidInput>>,
        _: CancelToken,
    ) -> EventStream<MidOutput> {
        self.run()
    }
}

struct Hosting {
    host: Arc<WebSocketHost>,
    runs: mpsc::UnboundedReceiver<oneshot::Receiver<()>>,
}

async fn hosting(role: Role) -> Hosting {
    let (sender, runs) = mpsc::unbounded_channel();
    let options = HostOptions::default()
        .max_connections(1)
        .handshake_timeout(NEVER);
    let addr = "127.0.0.1:0";
    let host = match role {
        Role::Stt => WebSocketHost::stt(addr, Held(sender), options).await,
        Role::Tts => WebSocketHost::tts(addr, Held(sender), options).await,
        Role::Mid => WebSocketHost::mid(addr, Held(sender), options).await,
    };
    Hosting {
        host: Arc::new(host.unwrap()),
        runs,
    }
}

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn client(addr: SocketAddr) -> Client {
    connect_async(format!("ws://{addr}")).await.unwrap().0
}

async fn greet(ws: &mut Client, role: Role) {
    let hello = json!({"v": 1, "type": "hello", "role": role.name()});
    ws.send(Message::text(hello.to_string())).await.unwrap();
    assert_eq!(text_of(ws).await["type"], "hello");
}

fn host_audio_line(role: Role) -> Message {
    let kind = match role {
        Role::Stt => "audio",
        Role::Tts => "text",
        Role::Mid => "user_audio",
    };
    let line = json!({"v": 1, "type": kind, "turn_id": 0, "seq": 0, "delta": "a",
        "audio": {"id": 0, "sample_rate": 16000, "samples": 4}});
    Message::text(line.to_string())
}

#[tokio::test]
async fn the_host_ends_a_run_at_once_on_a_close() {
    for role in ROLES {
        for (name, messages) in [
            ("between messages", Vec::new()),
            ("no samples", vec![host_audio_line(role)]),
            (
                "half a samples message",
                vec![host_audio_line(role), first_fragment(8)],
            ),
        ] {
            let case = format!("host, {name}, {role:?}");
            let mut hosting = hosting(role).await;
            let mut ws = client(hosting.host.local_addr()).await;
            at_once(&case, async {
                greet(&mut ws, role).await;
                let run = hosting.runs.recv().await.unwrap();
                for message in messages {
                    ws.send(message).await.unwrap();
                }
                ws.send(Message::Close(None)).await.unwrap();
                run.await.unwrap_err();
            })
            .await;
        }
    }
}

#[tokio::test]
async fn the_host_frees_a_connection_closed_before_its_hello() {
    for role in ROLES {
        let hosting = hosting(role).await;
        let addr = hosting.host.local_addr();
        let mut first = client(addr).await;
        at_once(&format!("host, before the hello, {role:?}"), async {
            first.send(Message::Close(None)).await.unwrap();
            while let Some(Ok(_)) = first.next().await {}
            greet(&mut client(addr).await, role).await;
        })
        .await;
    }
}
