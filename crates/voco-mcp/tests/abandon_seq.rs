mod common;

use std::panic::resume_unwind;
use std::sync::Arc;

use common::{connect, instant};
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Event, EventStream, Mid, MidInput, MidOutput, Tts, TtsInput,
    TtsOutput, TurnId, Usage,
};
use voco_mcp::McpServer;

struct ScriptedMid {
    events: Vec<(u64, MidOutput)>,
    crashes: bool,
}

impl Mid for ScriptedMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let events = self
            .events
            .iter()
            .map(|(seq, kind)| Ok(Event::new(TurnId(0), *seq, kind.clone())))
            .collect::<Vec<_>>();
        let scripted = stream::iter(events);
        if self.crashes {
            scripted
                .chain(stream::poll_fn(|_| {
                    resume_unwind(Box::new("the mid crashed"))
                }))
                .boxed()
        } else {
            scripted.boxed()
        }
    }
}

struct CrashingTts;

impl Tts for CrashingTts {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_audio(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        _cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        input
            .map(|_| resume_unwind(Box::new("the tts crashed")))
            .boxed()
    }
}

fn delta(text: &str) -> MidOutput {
    MidOutput::TextDelta {
        text: text.to_owned(),
    }
}

fn done() -> MidOutput {
    MidOutput::Done {
        usage: Usage::default(),
    }
}

async fn crashed_turn(mid: ScriptedMid) -> Vec<Value> {
    let server = McpServer::new(Arc::new(mid), Arc::new(CrashingTts), instant());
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
    page["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|event| event["stage"] == json!("mid"))
        .cloned()
        .collect()
}

fn abandon_errors(events: &[Value]) -> Vec<&Value> {
    events
        .iter()
        .filter(|event| {
            event["kind"]["type"] == json!("error")
                && event["kind"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("stopped unexpectedly"))
        })
        .collect()
}

#[tokio::test]
async fn a_crash_after_a_delta_just_below_the_last_seq_gets_its_error_at_the_last_seq() {
    let mid = ScriptedMid {
        events: vec![(u64::MAX - 1, delta("a"))],
        crashes: true,
    };
    let events = crashed_turn(mid).await;
    assert_eq!(events.len(), 2, "{events:?}");
    let errors = abandon_errors(&events);
    assert_eq!(errors.len(), 1, "{events:?}");
    assert_eq!(errors[0]["seq"], json!(u64::MAX));
}

#[tokio::test]
async fn a_crash_after_done_just_below_the_last_seq_gets_its_error_at_the_last_seq() {
    let mid = ScriptedMid {
        events: vec![(u64::MAX - 1, done())],
        crashes: false,
    };
    let events = crashed_turn(mid).await;
    assert_eq!(events.len(), 2, "{events:?}");
    let errors = abandon_errors(&events);
    assert_eq!(errors.len(), 1, "{events:?}");
    assert_eq!(errors[0]["seq"], json!(u64::MAX));
}

#[tokio::test]
async fn a_crash_after_done_at_the_last_seq_still_gets_an_error_event() {
    let mid = ScriptedMid {
        events: vec![(u64::MAX - 1, delta("a")), (u64::MAX, done())],
        crashes: false,
    };
    let events = crashed_turn(mid).await;
    assert_eq!(events.len(), 3, "{events:?}");
    assert_eq!(events[1]["kind"]["type"], json!("done"));
    let errors = abandon_errors(&events);
    assert_eq!(errors.len(), 1, "{events:?}");
    assert_eq!(errors[0]["seq"], json!(u64::MAX));
}
