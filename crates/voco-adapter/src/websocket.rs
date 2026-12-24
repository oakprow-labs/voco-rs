use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use std::{fmt, io};

use futures::future::BoxFuture;
use futures::{FutureExt, Sink, SinkExt, Stream, StreamExt, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::timeout;
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use voco_core::Error;

use crate::hidden;
use crate::launch::{Channel, Launch};

/// The most bytes one message may hold: a frame of 2^24 samples, the largest
/// the reader accepts.
pub(crate) const MAX_MESSAGE_BYTES: usize = 1 << 26;

pub(crate) fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES))
}

/// A [`Launch`] that connects to a backend's WebSocket server.
///
/// The messages are those of the stdio adapter: each line is one text
/// message, without its newline, and the samples of an `audio` message are
/// one binary message right after it (none for a frame of zero samples). A
/// cancel closes the connection after the `cancel` message, as it closes the
/// pipes of a child. A connection that ends, for this or any other reason, is
/// closed with a WebSocket Close frame, and a Close from the backend is
/// answered with one. Both are best effort: nothing is sent once the peer has
/// stalled for 250 ms, the transport has failed or the runtime is gone. Only
/// `ws://` addresses work; there is no TLS.
///
/// `Debug` and the errors hide what stands before an `@` and after a `?` in
/// the address, such as a password or a token.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WebSocketLaunch {
    /// The address of the backend, such as `ws://127.0.0.1:9000`.
    pub url: String,
    /// How long the TCP connection and the WebSocket handshake may take.
    /// Default 5 seconds.
    pub connect_timeout: Duration,
}

impl WebSocketLaunch {
    /// Makes a launcher that connects to `url` with the default
    /// [`connect_timeout`](WebSocketLaunch::connect_timeout).
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            connect_timeout: Duration::from_secs(5),
        }
    }

    /// Sets [`connect_timeout`](WebSocketLaunch::connect_timeout).
    pub fn connect_timeout(mut self, value: Duration) -> Self {
        self.connect_timeout = value;
        self
    }
}

impl fmt::Debug for WebSocketLaunch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            url,
            connect_timeout,
        } = self;
        f.debug_struct("WebSocketLaunch")
            .field("url", &hidden::address(url))
            .field("connect_timeout", connect_timeout)
            .finish()
    }
}

impl Launch for WebSocketLaunch {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>> {
        let url = self.url.clone();
        let wait = self.connect_timeout;
        async move {
            let failed = |e: &dyn fmt::Display| {
                let url = hidden::address(&url);
                Error::Backend(format!("adapter: connecting to {url}: {e}"))
            };
            let connecting = connect_async_with_config(url.as_str(), Some(config()), true);
            let (socket, _) = timeout(wait, connecting)
                .await
                .map_err(|_| failed(&format_args!("timed out after {wait:?}")))?
                .map_err(|e| failed(&e))?;
            let (sink, stream) = socket.split();
            let reader = MessageReader::new(stream);
            let boundaries = reader.boundaries();
            Ok(Channel::new(reader, MessageWriter::new(sink))
                .unlimited()
                .framed(boundaries))
        }
        .boxed()
    }
}

/// How long a dropped reader keeps reading for the peer's Close frame, and a
/// dropped writer keeps trying to send its own.
const DRAIN_BOUND: Duration = Duration::from_millis(250);

/// The kind and length of one data message.
#[derive(Clone, Copy)]
pub(crate) enum Received {
    Text(usize),
    Binary(usize),
}

/// The message boundaries the byte stream of a [`MessageReader`] loses: the
/// first data message received since the last [`Boundaries::take`].
#[derive(Clone, Default)]
pub(crate) struct Boundaries(Arc<Mutex<Option<Received>>>);

impl Boundaries {
    fn record(&self, message: Received) {
        self.slot().get_or_insert(message);
    }

    pub(crate) fn first(&self) -> Option<Received> {
        *self.slot()
    }

    pub(crate) fn take(&self) -> Option<Received> {
        self.slot().take()
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Received>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct MessageReader<S: DrainStream> {
    stream: Option<S>,
    pending: Vec<u8>,
    at: usize,
    closed: bool,
    boundaries: Boundaries,
}

impl<S: DrainStream> MessageReader<S> {
    pub(crate) fn new(stream: S) -> Self {
        Self {
            stream: Some(stream),
            pending: Vec::new(),
            at: 0,
            closed: false,
            boundaries: Boundaries::default(),
        }
    }

    pub(crate) fn boundaries(&self) -> Boundaries {
        self.boundaries.clone()
    }
}

pub(crate) trait DrainStream:
    Stream<Item = Result<Message, WsError>> + Send + Unpin + 'static
{
}

impl<S: Stream<Item = Result<Message, WsError>> + Send + Unpin + 'static> DrainStream for S {}

/// Closing a socket that still has unread inbound data makes some systems
/// reset the connection, which can discard a `cancel` the peer has not read
/// yet. So a reader that is dropped before the peer's Close keeps the socket
/// open in the background, reading and discarding, until the Close arrives or
/// [`DRAIN_BOUND`] passes.
impl<S: DrainStream> Drop for MessageReader<S> {
    fn drop(&mut self) {
        let (Some(mut stream), false) = (self.stream.take(), self.closed) else {
            return;
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            let _ = timeout(DRAIN_BOUND, async {
                while let Some(Ok(message)) = stream.next().await {
                    if matches!(message, Message::Close(_)) {
                        break;
                    }
                }
            })
            .await;
        });
    }
}

impl<S: DrainStream> AsyncRead for MessageReader<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if this.at < this.pending.len() {
                let take = buf.remaining().min(this.pending.len() - this.at);
                buf.put_slice(&this.pending[this.at..this.at + take]);
                this.at += take;
                return Poll::Ready(Ok(()));
            }
            if this.closed {
                return Poll::Ready(Ok(()));
            }
            let Some(stream) = this.stream.as_mut() else {
                return Poll::Ready(Ok(()));
            };
            match ready!(Pin::new(stream).poll_next(cx)) {
                None | Some(Ok(Message::Close(_))) => {
                    this.closed = true;
                    return Poll::Ready(Ok(()));
                }
                Some(Err(WsError::ConnectionClosed | WsError::AlreadyClosed)) => {
                    this.closed = true;
                    return Poll::Ready(Ok(()));
                }
                Some(Err(e)) => {
                    this.closed = true;
                    return Poll::Ready(Err(io::Error::other(e)));
                }
                Some(Ok(Message::Text(text))) => {
                    this.boundaries.record(Received::Text(text.len()));
                    this.pending.clear();
                    this.pending.extend_from_slice(text.as_bytes());
                    this.pending.push(b'\n');
                    this.at = 0;
                }
                Some(Ok(Message::Binary(bytes))) => {
                    this.boundaries.record(Received::Binary(bytes.len()));
                    this.pending.clear();
                    this.pending.extend_from_slice(&bytes);
                    this.at = 0;
                }
                Some(Ok(_)) => {}
            }
        }
    }
}

pub(crate) struct MessageWriter<S: CloseSink> {
    sink: Option<S>,
    buffer: Vec<u8>,
    queued: VecDeque<Message>,
    closed: bool,
}

pub(crate) trait CloseSink: Sink<Message, Error = WsError> + Send + Unpin + 'static {}

impl<S: Sink<Message, Error = WsError> + Send + Unpin + 'static> CloseSink for S {}

/// A writer that is dropped before [`AsyncWrite::poll_shutdown`] has finished,
/// as when its task is aborted, closes the socket in the background: it sends
/// Close, or the reply to the peer's Close, and gives up after
/// [`DRAIN_BOUND`].
impl<S: CloseSink> Drop for MessageWriter<S> {
    fn drop(&mut self) {
        let (Some(mut sink), false) = (self.sink.take(), self.closed) else {
            return;
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            let _ = timeout(DRAIN_BOUND, sink.close()).await;
        });
    }
}

fn gone() -> io::Error {
    io::ErrorKind::NotConnected.into()
}

impl<S: CloseSink> MessageWriter<S> {
    pub(crate) fn new(sink: S) -> Self {
        Self {
            sink: Some(sink),
            buffer: Vec::new(),
            queued: VecDeque::new(),
            closed: false,
        }
    }

    fn queue_buffer(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::take(&mut self.buffer);
        let (line, samples) = match bytes.iter().position(|&b| b == b'\n') {
            Some(end) => (&bytes[..end], &bytes[end + 1..]),
            None => (&bytes[..], &bytes[..0]),
        };
        let line =
            std::str::from_utf8(line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        self.queued.push_back(Message::text(line));
        if !samples.is_empty() {
            self.queued.push_back(Message::binary(samples.to_vec()));
        }
        Ok(())
    }
}

impl<S: CloseSink> MessageWriter<S> {
    fn poll_send(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let sink = self.sink.as_mut().ok_or_else(gone)?;
        while !self.queued.is_empty() {
            ready!(sink.poll_ready_unpin(cx)).map_err(io::Error::other)?;
            if let Some(message) = self.queued.pop_front() {
                sink.start_send_unpin(message).map_err(io::Error::other)?;
            }
        }
        sink.poll_flush_unpin(cx).map_err(io::Error::other)
    }
}

impl<S: CloseSink> AsyncWrite for MessageWriter<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.buffer.extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.queue_buffer()?;
        self.poll_send(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.buffer.clear();
        self.queued.clear();
        let sink = self.sink.as_mut().ok_or_else(gone)?;
        ready!(sink.poll_close_unpin(cx)).map_err(io::Error::other)?;
        self.closed = true;
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    struct StalledSink(Arc<AtomicBool>);

    impl Drop for StalledSink {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    impl Sink<Message> for StalledSink {
        type Error = WsError;

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), WsError>> {
            Poll::Pending
        }

        fn start_send(self: Pin<&mut Self>, _: Message) -> Result<(), WsError> {
            Ok(())
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), WsError>> {
            Poll::Pending
        }

        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), WsError>> {
            Poll::Pending
        }
    }

    async fn settle() {
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_writer_gives_a_stalled_peer_exactly_the_bound_to_take_the_close() {
        let dropped = Arc::new(AtomicBool::new(false));
        drop(MessageWriter::new(StalledSink(dropped.clone())));
        settle().await;
        tokio::time::advance(DRAIN_BOUND - Duration::from_millis(1)).await;
        settle().await;
        assert!(!dropped.load(Ordering::SeqCst), "given up too early");
        tokio::time::advance(Duration::from_millis(2)).await;
        settle().await;
        assert!(
            dropped.load(Ordering::SeqCst),
            "still waiting past the bound"
        );
    }
}
