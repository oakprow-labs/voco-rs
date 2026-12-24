use std::collections::VecDeque;
use std::error::Error as StdError;
use std::future::{Future, pending};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt, select_biased};
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Incoming};
use hyper::{Method, Request as HttpRequest};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client as HyperClient;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::crypto::aws_lc_rs::default_provider;
use rustls::{ClientConfig, RootCertStore};
use voco_core::{
    CancelToken, Error, Event, EventStream, History, MidInput, MidOutput, TextKind, TurnId, Usage,
};

use crate::sse::SseParser;

const CANCEL_POLL: Duration = Duration::from_millis(10);
const ERROR_BODY_LIMIT: usize = 4096;
const ERROR_BODY_WAIT: Duration = Duration::from_secs(1);

pub(crate) type Client = HyperClient<HttpsConnector<HttpConnector>, Full<Bytes>>;
type Input = BoxStream<'static, Event<MidInput>>;
type Build = Box<dyn FnOnce(History, String) -> Request + Send>;

pub(crate) fn client(base_url: &str) -> Result<Client, Error> {
    let builder = HttpsConnectorBuilder::new();
    let builder = if base_url
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("http://")
    {
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| Error::Backend(format!("building TLS configuration: {e}")))?
            .with_root_certificates(RootCertStore::empty())
            .with_no_client_auth();
        builder.with_tls_config(config)
    } else {
        builder
            .with_native_roots()
            .map_err(|e| Error::Backend(format!("loading root certificates: {e}")))?
    };
    let connector = builder.https_or_http().enable_http1().build();
    Ok(HyperClient::builder(TokioExecutor::new()).build(connector))
}

pub(crate) struct Request {
    pub(crate) uri: String,
    pub(crate) headers: Vec<(&'static str, String)>,
    pub(crate) body: String,
}

pub(crate) enum Item {
    Skip,
    Text(String),
    Done(Usage),
    Fail(String),
}

pub(crate) trait Protocol: Send + 'static {
    fn handle(&mut self, payload: &str) -> Item;
}

enum State {
    Waiting,
    Streaming(Incoming, SseParser),
    Finished,
}

struct Run<P> {
    client: Client,
    build: Option<Build>,
    protocol: P,
    input: Option<Input>,
    cancel: CancelToken,
    speculate: bool,
    max_event_bytes: usize,
    turn: TurnId,
    seq: u64,
    state: State,
    pending: VecDeque<MidOutput>,
    ending: bool,
}

pub(crate) fn run<P: Protocol>(
    client: Client,
    input: Input,
    cancel: CancelToken,
    speculate: bool,
    max_event_bytes: usize,
    build: impl FnOnce(History, String) -> Request + Send + 'static,
    protocol: P,
) -> EventStream<MidOutput> {
    let run = Run {
        client,
        build: Some(Box::new(build)),
        protocol,
        input: Some(input),
        cancel,
        speculate,
        max_event_bytes,
        turn: TurnId(0),
        seq: 0,
        state: State::Waiting,
        pending: VecDeque::new(),
        ending: false,
    };
    futures::stream::unfold(run, |mut run| async move {
        let item = run.next().await?;
        Some((item, run))
    })
    .boxed()
}

impl<P: Protocol> Run<P> {
    async fn next(&mut self) -> Option<Result<Event<MidOutput>, Error>> {
        loop {
            if self.discarded() {
                self.pending.clear();
                self.finish();
                return None;
            }
            if let Some(out) = self.pending.pop_front() {
                let seq = self.seq;
                self.seq += 1;
                return Some(Ok(Event::new(self.turn, seq, out)));
            }
            if self.ending {
                self.finish();
            }
            match self.state {
                State::Finished => return None,
                State::Waiting => self.begin().await,
                State::Streaming(..) => self.read().await,
            }
        }
    }

    fn discarded(&mut self) -> bool {
        self.cancel.is_cancelled()
            || (!self.pending.is_empty()
                && cancel_message(&mut self.input).now_or_never().is_some())
    }

    fn finish(&mut self) {
        self.state = State::Finished;
        self.input = None;
    }

    fn end_with_error(&mut self, message: String) {
        self.pending.push_back(MidOutput::Error { message });
        self.ending = true;
    }

    async fn begin(&mut self) {
        let Some(build) = self.build.take() else {
            return self.finish();
        };
        let Some((turn, history, text)) =
            await_request(&mut self.input, &self.cancel, self.speculate).await
        else {
            return self.finish();
        };
        self.turn = turn;
        let request = build(history, text);
        let mut builder = HttpRequest::builder().method(Method::POST).uri(request.uri);
        for (name, value) in request.headers {
            builder = builder.header(name, value);
        }
        let request = match builder.body(Full::new(Bytes::from(request.body))) {
            Ok(request) => request,
            Err(e) => return self.end_with_error(format!("building the request: {e}")),
        };
        let sent = guard(&self.cancel, &mut self.input, self.client.request(request)).await;
        match sent {
            None => self.finish(),
            Some(Err(e)) => self.end_with_error(format!("sending the request: {}", describe(&e))),
            Some(Ok(response)) => {
                let status = response.status();
                let body = response.into_body();
                if status.is_success() {
                    self.state = State::Streaming(body, SseParser::new(self.max_event_bytes));
                } else {
                    self.reject(status.as_u16(), body).await;
                }
            }
        }
    }

    async fn reject(&mut self, status: u16, body: Incoming) {
        match guard(&self.cancel, &mut self.input, error_body(body)).await {
            None => self.finish(),
            Some(text) => self.end_with_error(format!("HTTP {status}: {}", text.trim())),
        }
    }

    async fn read(&mut self) {
        let State::Streaming(body, sse) = &mut self.state else {
            return;
        };
        let frame = match guard(&self.cancel, &mut self.input, body.frame()).await {
            None => return self.finish(),
            Some(None) => {
                return self.end_with_error("connection closed before the stream ended".into());
            }
            Some(Some(Err(e))) => {
                return self.end_with_error(format!("reading the stream: {}", describe(&e)));
            }
            Some(Some(Ok(frame))) => frame,
        };
        let Some(data) = frame.data_ref() else { return };
        for payload in sse.push(data) {
            let payload = match payload {
                Ok(payload) => payload,
                Err(message) => {
                    self.end_with_error(message);
                    break;
                }
            };
            match self.protocol.handle(&payload) {
                Item::Skip => continue,
                Item::Text(text) => self.pending.push_back(MidOutput::TextDelta { text }),
                Item::Done(usage) => {
                    self.pending.push_back(MidOutput::Done { usage });
                    self.ending = true;
                }
                Item::Fail(message) => {
                    self.pending.push_back(MidOutput::Error { message });
                    self.ending = true;
                }
            }
            if self.ending {
                break;
            }
        }
    }
}

/// Reads the body of an error until it ends, has [`ERROR_BODY_LIMIT`] bytes or has taken
/// [`ERROR_BODY_WAIT`] in all. A part that comes at that moment still counts.
async fn error_body(mut body: impl Body<Data = Bytes> + Unpin) -> String {
    let mut bytes = Vec::new();
    let read = async {
        while bytes.len() < ERROR_BODY_LIMIT {
            let Some(Ok(frame)) = body.frame().await else {
                break;
            };
            if let Some(data) = frame.data_ref() {
                bytes.extend_from_slice(data);
            }
        }
    };
    // What came before the time was up is enough.
    _ = tokio::time::timeout(ERROR_BODY_WAIT, read).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

fn describe(error: &dyn StdError) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

async fn cancelled(cancel: &CancelToken) {
    while !cancel.is_cancelled() {
        tokio::time::sleep(CANCEL_POLL).await;
    }
}

async fn cancel_message(input: &mut Option<Input>) {
    if let Some(stream) = input.as_mut() {
        while let Some(event) = stream.next().await {
            if matches!(event.kind, MidInput::Cancel(_)) {
                return;
            }
        }
        *input = None;
    }
    pending::<()>().await
}

async fn await_request(
    input: &mut Option<Input>,
    cancel: &CancelToken,
    speculate: bool,
) -> Option<(TurnId, History, String)> {
    let mut history = History::new();
    let mut cancelled = pin!(cancelled(cancel).fuse());
    let stream = input.as_mut()?;
    loop {
        select_biased! {
            () = cancelled => return None,
            event = stream.next().fuse() => {
                let event = event?;
                match event.kind {
                    MidInput::History(earlier) => history = earlier,
                    MidInput::UserText { kind: TextKind::Final, text, .. } => {
                        return Some((event.turn_id, history, text));
                    }
                    MidInput::UserText { kind: TextKind::Partial, text, speculative: true }
                        if speculate =>
                    {
                        return Some((event.turn_id, history, text));
                    }
                    MidInput::Cancel(_) => return None,
                    _ => {}
                }
            },
        }
    }
}

async fn guard<F: Future>(
    cancel: &CancelToken,
    input: &mut Option<Input>,
    work: F,
) -> Option<F::Output> {
    let mut work = pin!(work.fuse());
    let mut cancelled = pin!(cancelled(cancel).fuse());
    let mut message = pin!(cancel_message(input).fuse());
    select_biased! {
        value = work => Some(value),
        () = cancelled => None,
        () = message => None,
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use futures::stream;
    use http_body_util::StreamBody;
    use hyper::body::Frame;
    use tokio::time::{Instant, sleep, timeout};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(1);
    const MS: Duration = Duration::from_millis(1);

    /// A body whose parts come after these waits, and that then ends or stays open.
    fn body(
        parts: &[(Duration, &str)],
        ends: bool,
    ) -> impl Body<Data = Bytes, Error = Infallible> + Unpin + use<> {
        let parts: Vec<_> = parts
            .iter()
            .map(|(wait, part)| (*wait, Bytes::copy_from_slice(part.as_bytes())))
            .collect();
        let parts = stream::iter(parts).then(|(wait, part)| async move {
            sleep(wait).await;
            Ok(Frame::data(part))
        });
        let rest = if ends {
            stream::empty().boxed()
        } else {
            stream::pending().boxed()
        };
        StreamBody::new(parts.chain(rest).boxed())
    }

    /// What is read of a body, and how long that takes.
    async fn read(body: impl Body<Data = Bytes> + Unpin) -> (String, Duration) {
        let start = Instant::now();
        let text = timeout(LIMIT * 60, error_body(body)).await;
        (text.expect("no end"), start.elapsed())
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_that_stops_is_read_for_the_limit() {
        assert_eq!(read(body(&[], false)).await, (String::new(), LIMIT));
        let stops = body(&[(MS, "no "), (MS, "key")], false);
        assert_eq!(read(stops).await, ("no key".into(), LIMIT));
    }

    #[tokio::test(start_paused = true)]
    async fn a_part_counts_if_it_comes_by_the_limit() {
        for (wait, text) in [
            (LIMIT - MS, "no key"),
            (LIMIT, "no key"),
            (LIMIT + MS, "no "),
        ] {
            let late = body(&[(Duration::ZERO, "no "), (wait, "key")], false);
            assert_eq!(read(late).await, (text.into(), LIMIT), "{wait:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn parts_do_not_extend_the_limit() {
        let drip = [(LIMIT / 4, "x"); 100];
        assert_eq!(read(body(&drip, false)).await, ("xxxx".into(), LIMIT));
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_that_ends_is_not_waited_for() {
        for wait in [Duration::ZERO, LIMIT - MS] {
            let whole = body(&[(wait, "no key")], true);
            assert_eq!(read(whole).await, ("no key".into(), wait));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_is_read_until_it_has_at_least_4096_bytes() {
        for (size, wait) in [(4095, LIMIT), (4096, MS), (4097, MS)] {
            let (text, took) = read(body(&[(MS, &"x".repeat(size))], false)).await;
            assert_eq!((text.len(), took), (size, wait));
        }
        let parts = [(MS, &*"x".repeat(4095)), (MS, "xxx"), (MS, "x")];
        let (text, took) = read(body(&parts, false)).await;
        assert_eq!((text.len(), took), (4098, MS * 2));
    }
}
