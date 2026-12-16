#![allow(dead_code, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Recorded {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub at: Instant,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub enum Reply {
    Body(Vec<u8>),
    Status(u16),
    Redirect(u16, String),
    Raw(Vec<u8>),
    Chunked(Vec<u8>),
    Hang,
    Paced {
        length: usize,
        pieces: Vec<(Duration, Vec<u8>)>,
    },
    Partial {
        content_range: Option<String>,
        body: Vec<u8>,
    },
}

pub struct Server {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Recorded>>>,
}

impl Server {
    pub fn start(handler: impl Fn(&Recorded) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let handler = Arc::clone(&handler);
                let log = Arc::clone(&log);
                std::thread::spawn(move || serve(stream, &*handler, &log));
            }
        });
        Self { addr, seen }
    }

    pub fn serving(body: Vec<u8>) -> Self {
        Self::start(move |_| Reply::Body(body.clone()))
    }

    pub fn serving_ranges(file: Vec<u8>) -> Self {
        Self::start(move |r| match r.header("range").and_then(parse_range) {
            Some((start, end)) if start < file.len() => {
                let end = end.min(file.len() - 1);
                Reply::Partial {
                    content_range: Some(format!("bytes {start}-{end}/{}", file.len())),
                    body: file[start..=end].to_vec(),
                }
            }
            _ => Reply::Body(file.clone()),
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    pub fn localhost_url(&self) -> String {
        format!("http://localhost:{}", self.addr.port())
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.seen.lock().expect("log").clone()
    }

    pub fn count(&self) -> usize {
        self.requests().len()
    }
}

fn parse_range(value: &str) -> Option<(usize, usize)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?))
}

fn serve(mut stream: TcpStream, handler: &dyn Fn(&Recorded) -> Reply, log: &Mutex<Vec<Recorded>>) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    log.lock().expect("log").push(request.clone());
    let reply = handler(&request);
    let _ = write_reply(&mut stream, reply);
}

fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        buf.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = text.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?.to_string();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Some(Recorded {
        path,
        headers,
        at: Instant::now(),
    })
}

fn write_reply(stream: &mut TcpStream, reply: Reply) -> std::io::Result<()> {
    match reply {
        Reply::Body(body) => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )?;
            stream.write_all(&body)
        }
        Reply::Status(code) => write!(
            stream,
            "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
        Reply::Redirect(code, location) => write!(
            stream,
            "HTTP/1.1 {code} Moved\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
        Reply::Raw(bytes) => stream.write_all(&bytes),
        Reply::Chunked(body) => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
            )?;
            for piece in body.chunks(1000) {
                write!(stream, "{:x}\r\n", piece.len())?;
                stream.write_all(piece)?;
                stream.write_all(b"\r\n")?;
            }
            stream.write_all(b"0\r\n\r\n")
        }
        Reply::Hang => {
            std::thread::sleep(Duration::from_secs(10));
            Ok(())
        }
        Reply::Paced { length, pieces } => {
            stream.set_nodelay(true)?;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            )?;
            stream.flush()?;
            let mut sent = 0;
            for (gap, piece) in pieces {
                std::thread::sleep(gap);
                stream.write_all(&piece)?;
                stream.flush()?;
                sent += piece.len();
            }
            if sent < length {
                std::thread::sleep(Duration::from_secs(10));
            }
            Ok(())
        }
        Reply::Partial {
            content_range,
            body,
        } => {
            write!(stream, "HTTP/1.1 206 Partial Content\r\n")?;
            if let Some(range) = content_range {
                write!(stream, "Content-Range: {range}\r\n")?;
            }
            write!(
                stream,
                "Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )?;
            stream.write_all(&body)
        }
    }
}
