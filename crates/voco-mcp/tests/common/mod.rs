#![allow(dead_code, clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream, ReadHalf,
    WriteHalf,
};
use tokio::task::JoinHandle;
use voco_mcp::{McpServer, ServeError, ServerOptions};

pub const PROTOCOL: &str = "2025-11-25";
pub const DEADLINE: Duration = Duration::from_secs(10);

pub struct Client<R, W> {
    reader: BufReader<R>,
    writer: W,
    next_id: u64,
}

impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin> Client<R, W> {
    pub fn new(reader: R, writer: W) -> Self {
        Self {
            reader: BufReader::new(reader),
            writer,
            next_id: 1,
        }
    }

    pub async fn send(&mut self, message: Value) {
        let mut line = message.to_string();
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await.unwrap();
        self.writer.flush().await.unwrap();
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        tokio::time::timeout(DEADLINE, async {
            loop {
                let mut line = String::new();
                let read = self.reader.read_line(&mut line).await.unwrap();
                assert!(
                    read > 0,
                    "server closed the stream before answering {method}"
                );
                let message: Value = serde_json::from_str(&line).unwrap();
                if message["id"] == json!(id) {
                    return message;
                }
            }
        })
        .await
        .unwrap()
    }

    pub async fn begin_call(&mut self, tool: &str, arguments: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                         "params": {"name": tool, "arguments": arguments}}))
            .await;
        id
    }

    pub async fn replies(&mut self, ids: &[u64]) -> Vec<ToolReply> {
        let mut found: Vec<Option<Value>> = vec![None; ids.len()];
        tokio::time::timeout(DEADLINE, async {
            while found.iter().any(Option::is_none) {
                let mut line = String::new();
                let read = self.reader.read_line(&mut line).await.unwrap();
                assert!(read > 0, "server closed the stream before answering");
                let message: Value = serde_json::from_str(&line).unwrap();
                if let Some(slot) = ids.iter().position(|id| message["id"] == json!(id)) {
                    found[slot] = Some(message);
                }
            }
        })
        .await
        .unwrap();
        found
            .into_iter()
            .map(|message| tool_reply(&message.unwrap()))
            .collect()
    }

    pub async fn reply_within(&mut self, id: u64, limit: Duration) -> Option<ToolReply> {
        tokio::time::timeout(limit, async {
            loop {
                let mut line = String::new();
                let read = self.reader.read_line(&mut line).await.unwrap();
                assert!(read > 0, "server closed the stream before answering");
                let message: Value = serde_json::from_str(&line).unwrap();
                if message["id"] == json!(id) {
                    return tool_reply(&message);
                }
            }
        })
        .await
        .ok()
    }

    pub async fn initialize(&mut self) -> Value {
        let response = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {},
                    "clientInfo": {"name": "voco-mcp-test", "version": "0"}
                }),
            )
            .await;
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        response
    }

    pub async fn call_raw(&mut self, tool: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
            .await
    }

    pub async fn call(&mut self, tool: &str, arguments: Value) -> ToolReply {
        let response = self.call_raw(tool, arguments).await;
        let result = &response["result"];
        assert!(result.is_object(), "no result for {tool}: {response}");
        ToolReply {
            is_error: result["isError"] == json!(true),
            content: result["structuredContent"].clone(),
        }
    }

    pub async fn ok(&mut self, tool: &str, arguments: Value) -> Value {
        let reply = self.call(tool, arguments).await;
        assert!(!reply.is_error, "{tool} failed: {}", reply.content);
        reply.content
    }

    pub async fn err(&mut self, tool: &str, arguments: Value) -> String {
        let reply = self.call(tool, arguments).await;
        assert!(reply.is_error, "{tool} succeeded: {}", reply.content);
        reply.content["error"]
            .as_str()
            .unwrap_or_else(|| panic!("no error code in {}", reply.content))
            .to_owned()
    }

    pub async fn start_session(&mut self) -> String {
        let content = self.ok("start_session", json!({})).await;
        content["session_id"].as_str().unwrap().to_owned()
    }

    pub async fn events(&mut self, session: &str, cursor: u64) -> Value {
        self.ok(
            "stream_events",
            json!({"session_id": session, "cursor": cursor}),
        )
        .await
    }

    pub async fn wait_for_state(&mut self, session: &str, state: &str) -> Value {
        tokio::time::timeout(DEADLINE, async {
            loop {
                let page = self.events(session, 0).await;
                if page["state"] == json!(state) {
                    return page;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("session {session} never reached {state}"))
    }

    pub async fn wait_for_event(&mut self, session: &str, stage: &str, kind: &str) -> Value {
        tokio::time::timeout(DEADLINE, async {
            loop {
                let page = self.events(session, 0).await;
                let found = page["events"].as_array().unwrap().iter().any(|event| {
                    event["stage"] == json!(stage) && event["kind"]["type"] == json!(kind)
                });
                if found {
                    return page;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {stage} {kind} event in session {session}"))
    }
}

pub struct ToolReply {
    pub is_error: bool,
    pub content: Value,
}

fn tool_reply(message: &Value) -> ToolReply {
    let result = &message["result"];
    assert!(result.is_object(), "no result: {result}");
    ToolReply {
        is_error: result["isError"] == json!(true),
        content: result["structuredContent"].clone(),
    }
}

pub type TestClient = Client<ReadHalf<DuplexStream>, WriteHalf<DuplexStream>>;

pub struct Running {
    pub client: TestClient,
    pub server: JoinHandle<Result<(), ServeError>>,
}

pub async fn connect(server: McpServer) -> Running {
    let (client_end, server_end) = tokio::io::duplex(1 << 20);
    let (server_read, server_write) = tokio::io::split(server_end);
    let server = tokio::spawn(server.serve(server_read, server_write));
    let (client_read, client_write) = tokio::io::split(client_end);
    let mut client = Client::new(client_read, client_write);
    client.initialize().await;
    Running { client, server }
}

pub async fn fake(options: ServerOptions) -> Running {
    connect(McpServer::with_fakes(options)).await
}

pub fn instant() -> ServerOptions {
    ServerOptions::default().realtime_playback(false)
}

pub fn of_kind<'a>(events: &'a Value, stage: &str, kind: &str) -> Vec<&'a Value> {
    events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["stage"] == json!(stage) && event["kind"]["type"] == json!(kind))
        .collect()
}
