use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc::{UnboundedSender, unbounded};
use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt, select_biased};
use serde_json::{Map, Value};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, ToSocketAddrs};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::accept_async_with_config;
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput,
    Stt, SttEvent, TextKind, ToolResult, Tts, TtsInput, TtsOutput, TurnId,
};
use voco_wire::{Encoder, WireKind};

use crate::websocket::{MAX_MESSAGE_BYTES, MessageReader, MessageWriter, config};
use crate::wire::{self, Reader, Role};

/// How long the host waits for the peer to take its last messages before it
/// drops the connection.
const CLOSE_BOUND: Duration = Duration::from_secs(1);

/// How long the accept loop waits after a failed `accept` before trying again.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// Limits for a [`WebSocketHost`]. Start from [`HostOptions::default`] and
/// change fields with the setters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostOptions {
    /// The most connections served at once. A connection that arrives while
    /// this many are open is closed before the WebSocket upgrade. Default 16.
    pub max_connections: usize,
    /// How long a new connection may take to finish the upgrade and send its
    /// hello before it is closed. Default 5 seconds.
    pub handshake_timeout: Duration,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self {
            max_connections: 16,
            handshake_timeout: Duration::from_secs(5),
        }
    }
}

impl HostOptions {
    /// Sets [`max_connections`](HostOptions::max_connections).
    pub fn max_connections(mut self, value: usize) -> Self {
        self.max_connections = value;
        self
    }

    /// Sets [`handshake_timeout`](HostOptions::handshake_timeout).
    pub fn handshake_timeout(mut self, value: Duration) -> Self {
        self.handshake_timeout = value;
        self
    }
}

/// Hosts an STT, TTS or Mid backend over WebSocket: the server side of
/// [`WebSocketLaunch`](crate::WebSocketLaunch).
///
/// Each connection is one run of the backend. The host answers the peer's
/// hello with the backend's capabilities, feeds the peer's messages to
/// `Stt::run`, `Tts::run` or `Mid::run` and writes the events back, with the
/// messages of the stdio adapter. A hello for another role is answered with an
/// `error` message and the connection is closed.
///
/// A `cancel` message sets the run's [`CancelToken`], drops the run and closes
/// the connection; the cancel is not passed on as a `TtsInput::Cancel` or a
/// `MidInput::Cancel`, so a backend must watch its token. A peer that closes
/// after `end` ends the run the same way, with nothing more sent to it. A peer
/// that closes without `end` or `cancel`, a malformed message, an error from
/// the backend and a failed write all end the run the same way after a
/// best-effort `error` message to the peer.
///
/// Dropping the host stops accepting and ends every run. Only `ws://` is
/// served; there is no TLS.
pub struct WebSocketHost {
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Drop for WebSocketHost {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl WebSocketHost {
    /// Serves `backend` as an STT at `addr`. Binds at once; port 0 picks a
    /// free port, see [`local_addr`](WebSocketHost::local_addr).
    pub async fn stt(
        addr: impl ToSocketAddrs,
        backend: impl Stt + 'static,
        options: HostOptions,
    ) -> Result<Self, Error> {
        serve(addr, SttBackend(backend), options).await
    }

    /// Serves `backend` as a TTS at `addr`.
    pub async fn tts(
        addr: impl ToSocketAddrs,
        backend: impl Tts + 'static,
        options: HostOptions,
    ) -> Result<Self, Error> {
        serve(addr, TtsBackend(backend), options).await
    }

    /// Serves `backend` as a Mid at `addr`.
    pub async fn mid(
        addr: impl ToSocketAddrs,
        backend: impl Mid + 'static,
        options: HostOptions,
    ) -> Result<Self, Error> {
        serve(addr, MidBackend(backend), options).await
    }

    /// The address the host listens on.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }
}

async fn serve<R: Hosted>(
    addr: impl ToSocketAddrs,
    backend: R,
    options: HostOptions,
) -> Result<WebSocketHost, Error> {
    let failed = |e: std::io::Error| Error::Backend(format!("adapter host: binding: {e}"));
    let listener = TcpListener::bind(addr).await.map_err(failed)?;
    let addr = listener.local_addr().map_err(failed)?;
    let task = tokio::spawn(accept_loop(listener, Arc::new(backend), options));
    Ok(WebSocketHost { addr, task })
}

async fn accept_loop<R: Hosted>(listener: TcpListener, backend: Arc<R>, options: HostOptions) {
    let mut connections = JoinSet::new();
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            sleep(ACCEPT_RETRY).await;
            continue;
        };
        while connections.try_join_next().is_some() {}
        if connections.len() >= options.max_connections {
            continue;
        }
        connections.spawn(connection(
            backend.clone(),
            stream,
            options.handshake_timeout,
        ));
    }
}

trait Hosted: Send + Sync + 'static {
    type In: Send + 'static;
    type Out: WireKind + Send + 'static;
    const ROLE: Role;

    fn capabilities(&self) -> Capabilities;

    fn start(
        &self,
        input: BoxStream<'static, Self::In>,
        cancel: CancelToken,
    ) -> EventStream<Self::Out>;

    fn input(
        kind: &str,
        message: &Map<String, Value>,
        audio: Option<AudioFrame>,
    ) -> Result<Self::In, String>;
}

fn unknown(kind: &str) -> String {
    format!("unknown message type {kind}")
}

fn envelope(message: &Map<String, Value>) -> Result<(TurnId, u64), String> {
    Ok((
        TurnId(wire::uint(message, "turn_id")?),
        wire::uint(message, "seq")?,
    ))
}

fn frame(audio: Option<AudioFrame>, kind: &str) -> Result<AudioFrame, String> {
    audio.ok_or_else(|| format!("malformed message: {kind} without an audio object"))
}

struct SttBackend<B>(B);

impl<B: Stt + 'static> Hosted for SttBackend<B> {
    type In = AudioFrame;
    type Out = SttEvent;
    const ROLE: Role = Role::Stt;

    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }

    fn start(
        &self,
        input: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        self.0.run(input, cancel)
    }

    fn input(
        kind: &str,
        _: &Map<String, Value>,
        audio: Option<AudioFrame>,
    ) -> Result<AudioFrame, String> {
        match kind {
            "audio" => frame(audio, kind),
            other => Err(unknown(other)),
        }
    }
}

struct TtsBackend<B>(B);

impl<B: Tts + 'static> Hosted for TtsBackend<B> {
    type In = Event<TtsInput>;
    type Out = TtsOutput;
    const ROLE: Role = Role::Tts;

    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }

    fn start(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        self.0.run(input, cancel)
    }

    fn input(
        kind: &str,
        message: &Map<String, Value>,
        _: Option<AudioFrame>,
    ) -> Result<Event<TtsInput>, String> {
        let (turn, seq) = envelope(message)?;
        let input = match kind {
            "text" => TtsInput::Text {
                delta: wire::string(message, "delta")?,
            },
            "flush" => TtsInput::Flush,
            other => return Err(unknown(other)),
        };
        Ok(Event::new(turn, seq, input))
    }
}

struct MidBackend<B>(B);

impl<B: Mid + 'static> Hosted for MidBackend<B> {
    type In = Event<MidInput>;
    type Out = MidOutput;
    const ROLE: Role = Role::Mid;

    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }

    fn start(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        self.0.run(input, cancel)
    }

    fn input(
        kind: &str,
        message: &Map<String, Value>,
        audio: Option<AudioFrame>,
    ) -> Result<Event<MidInput>, String> {
        let (turn, seq) = envelope(message)?;
        let input = match kind {
            "user_text" => MidInput::UserText {
                kind: match wire::string(message, "text_kind")?.as_str() {
                    "partial" => TextKind::Partial,
                    "final" => TextKind::Final,
                    other => return Err(format!("unknown text_kind {other}")),
                },
                text: wire::string(message, "text")?,
                speculative: message
                    .get("speculative")
                    .and_then(Value::as_bool)
                    .ok_or("malformed message: speculative is not a boolean")?,
            },
            "user_audio" => MidInput::UserAudio {
                frame: frame(audio, kind)?,
            },
            "interrupted" => MidInput::Interrupted {
                heard_text: wire::string(message, "heard_text")?,
            },
            "tool_result" => MidInput::ToolResult(ToolResult::new(
                wire::string(message, "id")?,
                wire::string(message, "output")?,
            )),
            other => return Err(unknown(other)),
        };
        Ok(Event::new(turn, seq, input))
    }
}

enum Ended {
    Cancel,
    /// The peer closed the connection without `end`.
    Early,
    /// The peer closed the connection after `end`, so nothing more can reach it.
    Late,
}

async fn read_inputs<R: Hosted>(
    mut reader: Reader,
    input: UnboundedSender<R::In>,
) -> Result<Ended, String> {
    let mut ended = false;
    loop {
        let Some(message) = reader.message().await? else {
            return Ok(if ended { Ended::Late } else { Ended::Early });
        };
        let kind = wire::string(&message, "type")?;
        match kind.as_str() {
            "end" => {
                input.close_channel();
                ended = true;
                continue;
            }
            "cancel" => return Ok(Ended::Cancel),
            _ if ended => return Err(format!("{kind} message after end")),
            _ => {}
        }
        let audio = match message.get("audio") {
            Some(Value::Object(audio)) => Some(reader.audio(audio).await?),
            Some(_) => return Err("malformed message: audio is not an object".into()),
            None => None,
        };
        let _ = input.unbounded_send(R::input(&kind, &message, audio)?);
    }
}

async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    line: &str,
    samples: Option<&[f32]>,
) -> std::io::Result<()> {
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    if let Some(samples) = samples {
        writer.write_all(&wire::samples_to_bytes(samples)).await?;
    }
    writer.flush().await
}

async fn connection<R: Hosted>(backend: Arc<R>, stream: TcpStream, handshake: Duration) {
    let Ok(Some((reader, mut writer))) = timeout(handshake, greet(&*backend, stream)).await else {
        return;
    };
    let cancel = CancelToken::new();
    let (sender, receiver) = unbounded();
    let mut output = backend.start(receiver.boxed(), cancel.clone());
    let outcome = {
        let stopped = async {
            match read_inputs::<R>(reader, sender).await {
                Ok(Ended::Cancel | Ended::Late) => Ok(()),
                Ok(Ended::Early) => Err("the peer closed the connection early".to_string()),
                Err(message) => Err(message),
            }
        };
        let pumped = async {
            let mut encoder = Encoder::new();
            while let Some(item) = output.next().await {
                let encoded = encoder
                    .encode(&item.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                let samples = encoded.audio.as_ref().map(|frame| frame.samples.as_slice());
                send(&mut writer, &encoded.json, samples)
                    .await
                    .map_err(|e| format!("writing to the peer: {e}"))?;
            }
            Ok(())
        };
        let (mut stopped, mut pumped) = (pin!(stopped.fuse()), pin!(pumped.fuse()));
        select_biased! {
            outcome = stopped => outcome,
            outcome = pumped => outcome,
        }
    };
    cancel.cancel();
    drop(output);
    if let Err(message) = outcome {
        let _ = timeout(CLOSE_BOUND, send(&mut writer, &wire::error(&message), None)).await;
    }
    let _ = timeout(CLOSE_BOUND, writer.shutdown()).await;
}

/// Upgrades the connection and answers the hello, or refuses it. Returns the
/// reader and writer once the peer may start its run.
async fn greet<R: Hosted>(
    backend: &R,
    stream: TcpStream,
) -> Option<(Reader, impl AsyncWrite + Unpin + use<R>)> {
    let socket = accept_async_with_config(stream, Some(config()))
        .await
        .ok()?;
    let (sink, source) = futures::StreamExt::split(socket);
    let source = MessageReader::new(source);
    let boundaries = source.boundaries();
    let mut reader = Reader::with_line_limit(Box::new(source), MAX_MESSAGE_BYTES as u64)
        .framed(Some(boundaries));
    let mut writer = MessageWriter::new(sink);
    let refusal = match reader.message().await {
        Ok(Some(hello)) => match (wire::string(&hello, "type"), wire::string(&hello, "role")) {
            (Ok(kind), Ok(role)) if kind == "hello" && role == R::ROLE.name() => None,
            (Ok(kind), Ok(role)) if kind == "hello" => Some(format!(
                "this host serves role {}, not {role}",
                R::ROLE.name()
            )),
            _ => Some("expected a hello with a role".to_string()),
        },
        Ok(None) => return None,
        Err(message) => Some(message),
    };
    let reply = match &refusal {
        None => wire::hello_reply(R::ROLE, &backend.capabilities()),
        Some(message) => wire::error(message),
    };
    let sent = send(&mut writer, &reply, None).await;
    if refusal.is_some() || sent.is_err() {
        let _ = timeout(CLOSE_BOUND, writer.shutdown()).await;
        return None;
    }
    Some((reader, writer))
}
