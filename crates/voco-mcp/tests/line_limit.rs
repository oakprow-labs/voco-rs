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
use voco_mcp::{McpServer, ServeError};
use voco_wire::{Encoder, MAX_LINE_BYTES};

struct OneDeltaMid(String);

impl Mid for OneDeltaMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let text = self.0.clone();
        stream::iter([
            Ok(Event::new(TurnId(0), 0, MidOutput::TextDelta { text })),
            Ok(Event::new(
                TurnId(0),
                1,
                MidOutput::Done {
                    usage: Usage::default(),
                },
            )),
        ])
        .boxed()
    }
}

fn text_of_line_len(len: usize) -> String {
    let empty = Event::new(
        TurnId(0),
        0,
        MidOutput::TextDelta {
            text: String::new(),
        },
    );
    let overhead = Encoder::new()
        .encode(&empty)
        .map_or(0, |encoded| encoded.json.len());
    "a".repeat(len - overhead)
}

fn server(text: String) -> Result<McpServer, ServeError> {
    McpServer::new(
        Arc::new(OneDeltaMid(text)),
        Arc::new(ScriptedTts::new()),
        instant(),
    )
}

async fn first_turn(server: McpServer) -> Value {
    let mut run = connect(server).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hi"}))
        .await;
    let page = client.wait_for_state(&session, "idle").await;
    client
        .ok("send_text", json!({"session_id": session, "text": "again"}))
        .await;
    page
}

fn assert_refused(page: &Value, bytes: usize) {
    let events = &page["events"];
    assert!(of_kind(events, "mid", "text_delta").is_empty());
    assert!(of_kind(events, "mid", "done").is_empty());
    let errors = of_kind(events, "mid", "error");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["seq"], json!(1));
    let message = errors[0]["kind"]["message"].as_str().unwrap_or_default();
    assert!(message.contains(&bytes.to_string()), "{message}");
    assert!(message.contains(&MAX_LINE_BYTES.to_string()), "{message}");
}

#[tokio::test]
async fn a_delta_one_byte_under_the_line_limit_is_recorded() {
    let page = first_turn(server(text_of_line_len(MAX_LINE_BYTES - 1)).unwrap()).await;
    assert_eq!(of_kind(&page["events"], "mid", "text_delta").len(), 1);
    assert_eq!(of_kind(&page["events"], "mid", "done").len(), 1);
    assert!(of_kind(&page["events"], "mid", "error").is_empty());
}

#[tokio::test]
async fn a_delta_exactly_at_the_line_limit_is_recorded() {
    let page = first_turn(server(text_of_line_len(MAX_LINE_BYTES)).unwrap()).await;
    let deltas = of_kind(&page["events"], "mid", "text_delta");
    assert_eq!(deltas.len(), 1);
    assert_eq!(
        deltas[0]["kind"]["text"].as_str().map(str::len),
        Some(text_of_line_len(MAX_LINE_BYTES).len())
    );
    assert_eq!(of_kind(&page["events"], "mid", "done").len(), 1);
    assert!(of_kind(&page["events"], "mid", "error").is_empty());
}

#[tokio::test]
async fn a_delta_one_byte_over_the_line_limit_ends_the_turn_with_a_mid_error() {
    let page = first_turn(server(text_of_line_len(MAX_LINE_BYTES + 1)).unwrap()).await;
    assert_refused(&page, MAX_LINE_BYTES + 1);
}

#[tokio::test]
async fn the_stress_case_of_600_000_quotes_ends_the_turn_with_a_mid_error() {
    let page = first_turn(server("\"".repeat(600_000)).unwrap()).await;
    assert_refused(&page, 1_200_080);
}
