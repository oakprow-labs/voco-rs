mod common;

use common::*;
use voco_core::{Event, MidOutput};
use voco_test_sse::Step;

const LIMIT: usize = 1 << 20;

fn delta_line(text: &str) -> String {
    format!(
        "data: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"text_delta\",\"text\":\"{text}\"}}}}"
    )
}

fn text_for_line(len: usize) -> String {
    "x".repeat(len - delta_line("").len())
}

fn steps_with(line: String) -> Vec<Step> {
    vec![
        start(3),
        block_start(),
        Step::send(&format!("event: content_block_delta\n{line}\n\n")),
        msg_delta(1),
        done(),
    ]
}

fn error_message(out: &[Out]) -> Option<String> {
    out.iter().find_map(|e| match e {
        Ok(Event {
            kind: MidOutput::Error { message },
            ..
        }) => Some(message.clone()),
        _ => None,
    })
}

#[tokio::test]
async fn a_line_at_and_just_under_the_limit_passes() {
    for len in [LIMIT - 1, LIMIT] {
        let text = text_for_line(len);
        assert_eq!(delta_line(&text).len(), len);
        let server = serve(steps_with(delta_line(&text))).await;
        let out = collect(&mid(&server), "hi").await;
        assert_eq!(error_count(&out), 0, "{len}");
        assert_eq!(texts(&out), [text]);
        assert!(usage_of(&out).is_some());
    }
}

#[tokio::test]
async fn a_line_one_over_the_limit_ends_the_run_with_an_error() {
    let text = text_for_line(LIMIT + 1);
    let server = serve(steps_with(delta_line(&text))).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(error_count(&out), 1);
    assert!(texts(&out).is_empty());
    assert!(usage_of(&out).is_none());
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE line"), "{message}");
    assert!(matches!(
        out.last(),
        Some(Ok(Event {
            kind: MidOutput::Error { .. },
            ..
        }))
    ));
}

#[tokio::test]
async fn a_stream_with_no_newline_ends_with_an_error_past_the_limit() {
    let mut steps = vec![start(3), block_start()];
    let chunk = vec![b'a'; 4096];
    steps.extend((0..(LIMIT / 4096 + 8)).map(|_| Step::Send(chunk.clone())));
    steps.push(Step::WaitForClose);
    let server = serve(steps).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(error_count(&out), 1);
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE line"), "{message}");
    assert!(server.closed_at().await.is_some());
}

#[tokio::test]
async fn an_event_over_the_limit_ends_the_run_with_an_error() {
    let mut steps = vec![start(3), block_start()];
    let line = format!("data: {}\n", "a".repeat(LIMIT / 2));
    steps.push(Step::send(&format!("event: x\n{line}{line}\n")));
    steps.push(done());
    let server = serve(steps).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(error_count(&out), 1);
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE event"), "{message}");
}
