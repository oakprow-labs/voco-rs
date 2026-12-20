#![allow(clippy::unwrap_used, clippy::panic)]

use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const DEADLINE: Duration = Duration::from_secs(10);
const SPEC_VERSION: &str = "2025-06-18";

struct Wire {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Wire {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_voco-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            _child: child,
            stdin,
            stdout,
        }
    }

    async fn send_raw(&mut self, line: &str) {
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        self.stdin.write_all(b"\n").await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    async fn send(&mut self, message: Value) {
        self.send_raw(&message.to_string()).await;
    }

    async fn next(&mut self) -> Value {
        tokio::time::timeout(DEADLINE, async {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).await.unwrap();
            assert!(read > 0, "server closed the stream");
            serde_json::from_str(&line).unwrap()
        })
        .await
        .unwrap()
    }

    async fn request(&mut self, id: Value, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        self.next().await
    }

    async fn initialized() -> Self {
        let mut wire = Self::spawn();
        let reply = wire
            .request(json!(0), "initialize", initialize_params())
            .await;
        assert!(reply["result"].is_object(), "{reply}");
        wire.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        wire
    }
}

fn initialize_params() -> Value {
    json!({
        "protocolVersion": SPEC_VERSION,
        "capabilities": {},
        "clientInfo": {"name": "protocol-test", "version": "0"}
    })
}

fn error_code(reply: &Value) -> i64 {
    reply["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("no error code in {reply}"))
}

#[tokio::test]
async fn the_initialize_result_carries_the_fields_the_spec_requires() {
    let mut wire = Wire::spawn();
    let reply = wire
        .request(json!(1), "initialize", initialize_params())
        .await;

    assert_eq!(reply["jsonrpc"], json!("2.0"));
    assert_eq!(reply["id"], json!(1));
    assert!(reply.get("error").is_none(), "{reply}");
    let result = &reply["result"];
    assert_eq!(result["protocolVersion"], json!(SPEC_VERSION));
    assert!(result["capabilities"].is_object(), "{result}");
    assert!(result["capabilities"]["tools"].is_object(), "{result}");
    assert!(!result["serverInfo"]["name"].as_str().unwrap().is_empty());
    assert!(!result["serverInfo"]["version"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn an_unknown_method_is_error_32601() {
    let mut wire = Wire::initialized().await;
    let reply = wire.request(json!(7), "no/such/method", json!({})).await;

    assert_eq!(reply["id"], json!(7));
    assert_eq!(error_code(&reply), -32601);
    assert!(reply["error"]["message"].is_string(), "{reply}");
    assert!(reply.get("result").is_none(), "{reply}");
}

#[tokio::test]
async fn bad_params_are_error_32602() {
    let mut wire = Wire::initialized().await;

    let missing_name = wire
        .request(json!(1), "tools/call", json!({"arguments": {}}))
        .await;
    assert_eq!(missing_name["id"], json!(1));
    assert_eq!(error_code(&missing_name), -32602, "{missing_name}");

    let unknown_tool = wire
        .request(
            json!(2),
            "tools/call",
            json!({"name": "no_such_tool", "arguments": {}}),
        )
        .await;
    assert_eq!(unknown_tool["id"], json!(2));
    assert_eq!(error_code(&unknown_tool), -32602, "{unknown_tool}");
}

// JSON-RPC 2.0 asks for a -32700 reply with a null id here. The rmcp transport
// drops a line that is not valid JSON without replying (docs/enhancements.md),
// so this pins what the server does today: no reply, and the session goes on.
#[tokio::test]
async fn a_malformed_line_gets_no_reply_today_and_the_server_goes_on() {
    let mut wire = Wire::initialized().await;
    wire.send_raw("{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": ")
        .await;

    let ping = wire.request(json!(2), "ping", json!({})).await;
    assert_eq!(
        ping["id"],
        json!(2),
        "a reply to the malformed line: {ping}"
    );
    assert!(ping["result"].is_object(), "{ping}");
}

#[tokio::test]
async fn a_notification_gets_no_reply() {
    let mut wire = Wire::initialized().await;
    wire.send(
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                     "params": {"requestId": 99}}),
    )
    .await;
    wire.send(json!({"jsonrpc": "2.0", "method": "no/such/notification"}))
        .await;

    let ping = wire.request(json!("after"), "ping", json!({})).await;
    assert_eq!(
        ping["id"],
        json!("after"),
        "an earlier line was answered: {ping}"
    );
    assert!(ping["result"].is_object(), "{ping}");
}

#[tokio::test]
async fn the_reply_echoes_a_string_or_number_id_unchanged() {
    let mut wire = Wire::initialized().await;
    for id in [
        json!("req-7"),
        json!(""),
        json!(42),
        json!(0),
        json!(-1),
        json!(9_007_199_254_740_991_i64),
    ] {
        let reply = wire.request(id.clone(), "ping", json!({})).await;
        assert_eq!(reply["id"], id, "{reply}");
        assert!(reply["result"].is_object(), "{reply}");
    }
    let failing = wire
        .request(json!("bad-1"), "no/such/method", json!({}))
        .await;
    assert_eq!(failing["id"], json!("bad-1"));
}

#[tokio::test]
async fn every_listed_tool_has_a_name_and_an_object_input_schema() {
    let mut wire = Wire::initialized().await;
    let reply = wire.request(json!(1), "tools/list", json!({})).await;

    let tools = reply["result"]["tools"].as_array().unwrap();
    assert!(!tools.is_empty());
    let mut names = Vec::new();
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(!name.is_empty());
        assert_eq!(tool["inputSchema"]["type"], json!("object"), "{tool}");
        names.push(name);
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), tools.len(), "duplicate tool names");
}
