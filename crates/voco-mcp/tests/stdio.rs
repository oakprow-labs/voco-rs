mod common;

use std::process::Stdio;
use std::time::Duration;

use common::{Client, of_kind};
use serde_json::json;
use tokio::process::Command;

#[tokio::test]
async fn a_script_drives_a_voice_session_through_the_stdio_binary() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_voco-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut client = Client::new(stdout, stdin);

    let init = client.initialize().await;
    assert_eq!(init["result"]["serverInfo"]["name"], json!("voco-mcp"));
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hello"}))
        .await;
    let page = client.wait_for_state(&session, "idle").await;
    let deltas = of_kind(&page["events"], "mid", "text_delta");
    assert_eq!(deltas[0]["kind"]["text"], json!("echo: hello"));
    assert_eq!(of_kind(&page["events"], "tts", "done").len(), 1);
    let cancelled = client.ok("cancel", json!({"session_id": session})).await;
    assert_eq!(cancelled["state"], json!("cancelled"));

    drop(client);
    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status:?}");
}

#[tokio::test]
async fn a_script_waits_for_events_through_the_stdio_binary() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_voco-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut client = Client::new(stdout, stdin);

    tokio::time::timeout(Duration::from_secs(20), async {
        client.initialize().await;
        let session = client.start_session().await;
        client
            .ok(
                "send_text",
                json!({"session_id": session, "text": "x".repeat(400)}),
            )
            .await;
        let mut cursor = 0;
        let mut calls = 0;
        let mut tts_done = 0;
        loop {
            let page = client
                .ok(
                    "stream_events",
                    json!({"session_id": session, "cursor": cursor, "wait_ms": 10_000}),
                )
                .await;
            calls += 1;
            tts_done += of_kind(&page["events"], "tts", "done").len();
            cursor = page["next_cursor"].as_u64().unwrap();
            if page["state"] != json!("responding") {
                assert_eq!(page["state"], json!("idle"));
                break;
            }
        }
        assert_eq!(tts_done, 1);
        assert!(calls <= 5, "{calls} calls");
    })
    .await
    .unwrap();

    drop(client);
    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status:?}");
}
