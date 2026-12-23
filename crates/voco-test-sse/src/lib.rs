//! A scripted fake SSE server for tests. Listens on 127.0.0.1 and serves one connection per script.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify, oneshot};

/// One step of a [`Script`], run in order after the response head is written.
#[derive(Clone, Debug)]
pub enum Step {
    /// Write these bytes to the connection and flush.
    Send(Vec<u8>),
    /// Pause for this long. The pause ends early if the client closes the connection, which also ends the script.
    Wait(Duration),
    /// Hold the connection open until the client closes it, then end the script.
    WaitForClose,
}

impl Step {
    /// A [`Step::Send`] of the UTF-8 bytes of `text`.
    pub fn send(text: &str) -> Self {
        Step::Send(text.as_bytes().to_vec())
    }

    /// A [`Step::Wait`] of `ms` milliseconds.
    pub fn wait_ms(ms: u64) -> Self {
        Step::Wait(Duration::from_millis(ms))
    }
}

/// What the fake server answers to one connection: the response head, then the steps.
#[derive(Clone, Debug)]
pub struct Script {
    /// The HTTP status code of the response head.
    pub status: u16,
    /// The `content-type` header of the response head.
    pub content_type: String,
    /// The steps run after the head, in order. The server closes its write side after the last one.
    pub steps: Vec<Step>,
}

impl Script {
    /// A `200` response with `content-type: text/event-stream` that runs `steps`.
    pub fn sse(steps: Vec<Step>) -> Self {
        Self {
            status: 200,
            content_type: "text/event-stream".into(),
            steps,
        }
    }

    /// A response with the given status and a `content-type: application/json` body sent in one step.
    pub fn status(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "application/json".into(),
            steps: vec![Step::send(body)],
        }
    }
}

/// The request a client sent to the fake server.
#[derive(Clone, Debug)]
pub struct CapturedRequest {
    /// The HTTP method, such as `POST`.
    pub method: String,
    /// The request target, such as `/v1/messages`.
    pub path: String,
    /// The request headers in the order sent, with their names as sent.
    pub headers: Vec<(String, String)>,
    /// The request body decoded as UTF-8, with invalid bytes replaced.
    pub body: String,
}

impl CapturedRequest {
    /// The value of the header called `name`, matched without regard to case, or `None` if it was not sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct State {
    requests: Vec<Option<CapturedRequest>>,
    closed_at: Vec<Option<Instant>>,
}

impl State {
    fn slot(&mut self, n: usize) {
        if self.requests.len() <= n {
            self.requests.resize(n + 1, None);
            self.closed_at.resize(n + 1, None);
        }
    }
}

/// A fake server on `127.0.0.1` that answers each connection with the next script and records the requests it receives.
pub struct FakeServer {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    changed: Arc<Notify>,
}

impl FakeServer {
    /// Starts a server that answers its first connection with `script`. Fails if the port cannot be bound.
    pub async fn start(script: Script) -> std::io::Result<Self> {
        Self::start_each(vec![script]).await
    }

    /// Starts a server that answers the n-th connection with `scripts[n]` and accepts no connection after the last script. Fails if the port cannot be bound.
    pub async fn start_each(scripts: Vec<Script>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State::default()));
        let changed = Arc::new(Notify::new());
        let (st, ch) = (state.clone(), changed.clone());
        tokio::spawn(async move {
            for (n, script) in scripts.into_iter().enumerate() {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(serve(socket, script, n, st.clone(), ch.clone()));
            }
        });
        Ok(Self {
            addr,
            state,
            changed,
        })
    }

    /// The base URL of the server, such as `http://127.0.0.1:41234`, with no trailing slash.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The first request received, waiting up to five seconds for it. `None` if none arrives in that time.
    pub async fn request(&self) -> Option<CapturedRequest> {
        self.request_nth(0).await
    }

    /// When the client closed the first connection, waiting up to five seconds. `None` if it stayed open.
    pub async fn closed_at(&self) -> Option<Instant> {
        self.closed_at_nth(0).await
    }

    /// The n-th request received (counting from 0), waiting up to five seconds. `None` if none arrives in that time.
    pub async fn request_nth(&self, n: usize) -> Option<CapturedRequest> {
        self.wait(|s| s.requests.get(n).cloned().flatten()).await
    }

    /// When the client closed the n-th connection (counting from 0), waiting up to five seconds. `None` if it stayed open.
    pub async fn closed_at_nth(&self, n: usize) -> Option<Instant> {
        self.wait(|s| s.closed_at.get(n).copied().flatten()).await
    }

    async fn wait<T>(&self, pick: impl Fn(&State) -> Option<T>) -> Option<T> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let notified = self.changed.notified();
            if let Some(v) = pick(&*self.state.lock().await) {
                return Some(v);
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return None;
            }
        }
    }
}

async fn serve(
    socket: TcpStream,
    script: Script,
    n: usize,
    state: Arc<Mutex<State>>,
    changed: Arc<Notify>,
) {
    let (mut rd, mut wr) = socket.into_split();
    let Some((request, _)) = read_request(&mut rd).await else {
        return;
    };
    {
        let mut state = state.lock().await;
        state.slot(n);
        state.requests[n] = Some(request);
    }
    changed.notify_waiters();

    let (closed_tx, closed_rx) = oneshot::channel::<()>();
    let (st, ch) = (state.clone(), changed.clone());
    tokio::spawn(async move {
        let mut buf = [0u8; 256];
        while matches!(rd.read(&mut buf).await, Ok(n) if n > 0) {}
        let mut state = st.lock().await;
        state.slot(n);
        state.closed_at[n] = Some(Instant::now());
        drop(state);
        ch.notify_waiters();
        let _ = closed_tx.send(());
    });

    let head = format!(
        "HTTP/1.1 {} X\r\ncontent-type: {}\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n",
        script.status, script.content_type
    );
    let mut closed_rx = closed_rx;
    if wr.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    for step in script.steps {
        match step {
            Step::Send(bytes) => {
                if wr.write_all(&bytes).await.is_err() || wr.flush().await.is_err() {
                    return;
                }
            }
            Step::Wait(d) => tokio::select! {
                _ = tokio::time::sleep(d) => {}
                _ = &mut closed_rx => return,
            },
            Step::WaitForClose => {
                let _ = (&mut closed_rx).await;
                return;
            }
        }
    }
    let _ = wr.shutdown().await;
}

async fn read_request(
    rd: &mut tokio::net::tcp::OwnedReadHalf,
) -> Option<(CapturedRequest, Vec<u8>)> {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = rd.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let len = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < len {
        let n = rd.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&buf[..n]);
    }
    let extra = body.split_off(len);
    Some((
        CapturedRequest {
            method,
            path,
            headers,
            body: String::from_utf8_lossy(&body).to_string(),
        },
        extra,
    ))
}
