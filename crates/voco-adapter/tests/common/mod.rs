#![allow(dead_code, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use futures::FutureExt;
use futures::future::{BoxFuture, ready};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf,
};
use voco_adapter::{Channel, ChildCommand, Launch};
use voco_core::Error;

pub fn python() -> OsString {
    static FOUND: OnceLock<OsString> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            ["python3", "python"]
                .into_iter()
                .find(|name| {
                    Command::new(name)
                        .args(["-c", "import sys; print(sys.version_info[0])"])
                        .output()
                        .is_ok_and(|out| {
                            out.status.success()
                                && String::from_utf8_lossy(&out.stdout).trim() == "3"
                        })
                })
                .map(OsString::from)
                .expect("the adapter tests need Python 3 as python3 or python on PATH")
        })
        .clone()
}

fn crate_path(parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(PathBuf::from(env!("CARGO_MANIFEST_DIR")), |path, part| {
            path.join(part)
        })
}

pub fn sample_path(name: &str) -> PathBuf {
    crate_path(&["samples", name])
}

pub fn sample(name: &str) -> ChildCommand {
    ChildCommand::new(python()).arg("-B").arg(sample_path(name))
}

pub fn fixture_path(name: &str) -> PathBuf {
    crate_path(&["tests", "fixtures", name])
}

pub fn faulty(role: &str, fault: &str) -> ChildCommand {
    ChildCommand::new(python())
        .arg("-B")
        .arg(crate_path(&["tests", "fixtures", "faulty.py"]))
        .arg(role)
        .arg(fault)
}

type Script = dyn Fn(usize, PeerIo) -> BoxFuture<'static, ()> + Send + Sync;

pub struct Peer {
    script: Box<Script>,
    launches: std::sync::atomic::AtomicUsize,
}

impl Peer {
    pub fn new<F, Fut>(script: F) -> Self
    where
        F: Fn(usize, PeerIo) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        Self {
            script: Box::new(move |n, io| script(n, io).boxed()),
            launches: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Launch for Peer {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>> {
        let n = self
            .launches
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (host, peer) = tokio::io::duplex(1 << 16);
        let (reader, writer) = tokio::io::split(host);
        tokio::spawn((self.script)(n, PeerIo::new(peer)));
        ready(Ok(Channel::new(reader, writer))).boxed()
    }
}

pub struct PeerReader(BufReader<ReadHalf<DuplexStream>>);
pub struct PeerWriter(WriteHalf<DuplexStream>);

pub struct PeerIo {
    pub reader: PeerReader,
    pub writer: PeerWriter,
}

impl PeerIo {
    fn new(stream: DuplexStream) -> Self {
        let (reader, writer) = tokio::io::split(stream);
        Self {
            reader: PeerReader(BufReader::new(reader)),
            writer: PeerWriter(writer),
        }
    }

    pub async fn hello(&mut self, role: &str, capabilities: Value) -> Option<()> {
        let (hello, _) = self.reader.recv().await?;
        assert_eq!(hello, json!({"v": 1, "type": "hello", "role": role}));
        self.writer
            .send(json!({"v": 1, "type": "hello", "role": role, "capabilities": capabilities}))
            .await;
        Some(())
    }
}

impl PeerReader {
    pub async fn recv(&mut self) -> Option<(Value, Option<Vec<f32>>)> {
        let mut line = String::new();
        if self.0.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        let message: Value = serde_json::from_str(&line).expect("host sent valid JSON");
        let Some(count) = message["audio"]["samples"].as_u64() else {
            return Some((message, None));
        };
        let mut bytes = vec![0; count as usize * 4];
        self.0.read_exact(&mut bytes).await.ok()?;
        let samples = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Some((message, Some(samples)))
    }

    pub async fn raw_line(&mut self) -> Option<String> {
        let mut line = String::new();
        if self.0.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        line.pop();
        Some(line)
    }

    pub async fn until(&mut self, kind: &str) -> Option<Value> {
        loop {
            let (message, _) = self.recv().await?;
            if message["type"] == kind {
                return Some(message);
            }
        }
    }
}

impl PeerWriter {
    pub async fn line(&mut self, line: &str) {
        let _ = self.0.write_all(line.as_bytes()).await;
        let _ = self.0.write_all(b"\n").await;
        let _ = self.0.flush().await;
    }

    pub async fn send(&mut self, message: Value) {
        self.line(&message.to_string()).await;
    }

    pub async fn close(&mut self) {
        let _ = self.0.shutdown().await;
    }

    pub async fn samples(&mut self, samples: &[f32]) {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let _ = self.0.write_all(&bytes).await;
        let _ = self.0.flush().await;
    }
}

pub fn stt_caps() -> Value {
    json!({"takes_audio": true, "emits_text": true, "sample_rates": [16000]})
}

pub fn tts_caps() -> Value {
    json!({"takes_text": true, "emits_audio": true, "sample_rates": [16000]})
}

pub fn mid_caps() -> Value {
    json!({"takes_text": true, "emits_text": true})
}
