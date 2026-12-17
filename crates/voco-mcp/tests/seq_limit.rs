mod common;

use std::sync::Arc;

use common::{connect, instant, of_kind};
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Event, EventStream, Mid, MidInput, MidOutput, ScriptedTts, TurnId,
    Usage,
};
use voco_mcp::McpServer;
use voco_wire::MAX_LINE_BYTES;

struct SeqMid(Vec<(u64, MidOutput)>);

impl Mid for SeqMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let events: Vec<_> = self
            .0
            .iter()
            .map(|(seq, kind)| Ok(Event::new(TurnId(0), *seq, kind.clone())))
            .collect();
        stream::iter(events).boxed()
    }
}

fn delta(text: &str) -> MidOutput {
    MidOutput::TextDelta {
        text: text.to_owned(),
    }
}

fn overlong() -> MidOutput {
    delta(&"a".repeat(MAX_LINE_BYTES + 1))
}

fn done() -> MidOutput {
    MidOutput::Done {
        usage: Usage::default(),
    }
}

async fn mid_events(script: Vec<(u64, MidOutput)>) -> Vec<Value> {
    let server = McpServer::new(
        Arc::new(SeqMid(script)),
        Arc::new(ScriptedTts::new()),
        instant(),
    );
    assert!(server.is_ok());
    let Ok(server) = server else {
        return vec![];
    };
    let mut run = connect(server).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    let page = client.wait_for_state(&session, "idle").await;
    let events: Vec<Value> = page["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|event| event["stage"] == json!("mid"))
        .cloned()
        .collect();
    let seqs: Vec<u64> = events
        .iter()
        .map(|e| e["seq"].as_u64().unwrap_or_default())
        .collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
    events
}

fn error_messages(events: &[Value]) -> Vec<String> {
    let all = Value::Array(events.to_vec());
    of_kind(&all, "mid", "error")
        .iter()
        .map(|e| e["kind"]["message"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn a_delta_at_the_last_seq_is_replaced_by_one_error_event() {
    let events = mid_events(vec![(u64::MAX - 1, delta("a")), (u64::MAX, delta("b"))]).await;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["seq"], json!(u64::MAX - 1));
    assert_eq!(events[0]["kind"]["type"], json!("text_delta"));
    assert_eq!(events[1]["seq"], json!(u64::MAX));
    assert_eq!(error_messages(&events).len(), 1);
}

#[tokio::test]
async fn a_done_event_at_the_last_seq_is_recorded_without_an_error() {
    let events = mid_events(vec![(u64::MAX - 1, delta("a")), (u64::MAX, done())]).await;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1]["seq"], json!(u64::MAX));
    assert_eq!(events[1]["kind"]["type"], json!("done"));
}

#[tokio::test]
async fn an_overlong_event_at_the_last_seq_gets_one_error_event() {
    let events = mid_events(vec![(u64::MAX - 1, delta("a")), (u64::MAX, overlong())]).await;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1]["seq"], json!(u64::MAX));
    let messages = error_messages(&events);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("used up"), "{messages:?}");
}

#[tokio::test]
async fn an_overlong_error_at_the_last_seq_is_replaced_by_one_error_event() {
    let message = "a".repeat(MAX_LINE_BYTES + 1);
    let events = mid_events(vec![
        (u64::MAX - 1, delta("a")),
        (u64::MAX, MidOutput::Error { message }),
    ])
    .await;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1]["seq"], json!(u64::MAX));
    let messages = error_messages(&events);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("could not be sent"), "{messages:?}");
}

#[tokio::test]
async fn an_overlong_event_just_below_the_last_seq_gets_its_error_at_the_last_seq() {
    let events = mid_events(vec![(u64::MAX - 1, overlong())]).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["seq"], json!(u64::MAX));
    assert_eq!(error_messages(&events).len(), 1);
}

#[tokio::test]
async fn an_overlong_first_event_at_the_last_seq_gets_one_error_event() {
    let events = mid_events(vec![(u64::MAX, overlong())]).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["seq"], json!(u64::MAX));
    assert_eq!(error_messages(&events).len(), 1);
}
