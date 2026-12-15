//! A scripted fake SSE server for tests. Listens on 127.0.0.1, serves one connection.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify, oneshot};

#[derive(Clone, Debug)]
pub enum Step {
    Send(Vec<u8>),
    Wait(Duration),
    WaitForClose,
}

impl Step {
    pub fn send(text: &str) -> Self {
        Step::Send(text.as_bytes().to_vec())
    }

    pub fn wait_ms(ms: u64) -> Self {
        Step::Wait(Duration::from_millis(ms))
    }
}

#[derive(Clone, Debug)]
pub struct Script {
    pub status: u16,
    pub content_type: String,
    pub steps: Vec<Step>,
}

impl Script {
    pub fn sse(steps: Vec<Step>) -> Self {
        Self {
            status: 200,
            content_type: "text/event-stream".into(),
            steps,
        }
    }

    pub fn status(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "application/json".into(),
            steps: vec![Step::send(body)],
        }
    }
}

#[derive(Clone, Debug)]
pub struct CapturedRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl CapturedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct State {
    request: Option<CapturedRequest>,
    closed_at: Option<Instant>,
}

pub struct FakeServer {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    changed: Arc<Notify>,
}

impl FakeServer {
    pub async fn start(script: Script) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State::default()));
        let changed = Arc::new(Notify::new());
        let (st, ch) = (state.clone(), changed.clone());
        tokio::spawn(async move {
            if let Ok((socket, _)) = listener.accept().await {
                serve(socket, script, st, ch).await;
            }
        });
        Ok(Self {
            addr,
            state,
            changed,
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub async fn request(&self) -> Option<CapturedRequest> {
        self.wait(|s| s.request.clone()).await
    }

    pub async fn closed_at(&self) -> Option<Instant> {
        self.wait(|s| s.closed_at).await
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

async fn serve(socket: TcpStream, script: Script, state: Arc<Mutex<State>>, changed: Arc<Notify>) {
    let (mut rd, mut wr) = socket.into_split();
    let Some((request, _)) = read_request(&mut rd).await else {
        return;
    };
    state.lock().await.request = Some(request);
    changed.notify_waiters();

    let (closed_tx, closed_rx) = oneshot::channel::<()>();
    let (st, ch) = (state.clone(), changed.clone());
    tokio::spawn(async move {
        let mut buf = [0u8; 256];
        while matches!(rd.read(&mut buf).await, Ok(n) if n > 0) {}
        st.lock().await.closed_at = Some(Instant::now());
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
