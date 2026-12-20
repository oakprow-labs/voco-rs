mod common;

use common::*;
use voco_core::{Event, MidOutput};
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};
use voco_test_sse::Step;

const LIMIT: usize = 1 << 20;

fn delta_line(text: &str) -> String {
    format!("data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"{text}\"}}}}]}}")
}

fn text_for_line(len: usize) -> String {
    "x".repeat(len - delta_line("").len())
}

fn steps_with(line: String) -> Vec<Step> {
    vec![Step::send(&format!("{line}\n\n")), done()]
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
    let mut steps = vec![chunk("a")];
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
    let mut steps = vec![chunk("a")];
    let line = format!("data: {}\n", "a".repeat(LIMIT / 2));
    steps.push(Step::send(&format!("{line}{line}\n")));
    steps.push(done());
    let server = serve(steps).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(error_count(&out), 1);
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE event"), "{message}");
}

const SMALL: usize = 2000;

fn mid_with_cap(server: &voco_test_sse::FakeServer, cap: usize) -> OpenAiCompatMid {
    OpenAiCompatMid::new(OpenAiCompatConfig::new(server.url(), "test-model").max_event_bytes(cap))
        .expect("build")
}

#[test]
fn the_default_cap_is_one_mib() {
    assert_eq!(
        OpenAiCompatConfig::new("http://x", "m").max_event_bytes,
        LIMIT
    );
    assert_eq!(voco_mid_openai_compat::DEFAULT_MAX_EVENT_BYTES, LIMIT);
}

#[tokio::test]
async fn a_configured_cap_passes_a_line_at_it_and_ends_the_run_one_over() {
    for len in [SMALL - 1, SMALL] {
        let text = text_for_line(len);
        let server = serve(steps_with(delta_line(&text))).await;
        let out = collect(&mid_with_cap(&server, SMALL), "hi").await;
        assert_eq!(error_count(&out), 0, "{len}");
        assert_eq!(texts(&out), [text]);
    }
    let server = serve(steps_with(delta_line(&text_for_line(SMALL + 1)))).await;
    let out = collect(&mid_with_cap(&server, SMALL), "hi").await;
    assert_eq!(error_count(&out), 1);
    assert!(texts(&out).is_empty());
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE line over 2000 bytes"), "{message}");
    assert!(matches!(
        out.last(),
        Some(Ok(Event {
            kind: MidOutput::Error { .. },
            ..
        }))
    ));
}

fn two_line_event(joined_len: usize) -> String {
    let line = delta_line(&text_for_line(joined_len + 5));
    let json = &line["data: ".len()..];
    let (first, second) = json.split_at(json.find(',').unwrap_or(0) + 1);
    format!("data: {first}\ndata: {second}\n\n")
}

#[tokio::test]
async fn a_configured_cap_passes_an_event_at_it_and_ends_the_run_one_over() {
    let server = serve(vec![Step::send(&two_line_event(SMALL)), done()]).await;
    let out = collect(&mid_with_cap(&server, SMALL), "hi").await;
    assert_eq!(error_count(&out), 0, "{out:?}");
    assert_eq!(texts(&out).len(), 1);
    let server = serve(vec![Step::send(&two_line_event(SMALL + 1)), done()]).await;
    let out = collect(&mid_with_cap(&server, SMALL), "hi").await;
    assert_eq!(error_count(&out), 1);
    assert!(texts(&out).is_empty());
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE event over 2000 bytes"), "{message}");
}

#[tokio::test]
async fn a_raised_cap_passes_a_two_mib_event() {
    let text = text_for_line(2 << 20);
    let server = serve(steps_with(delta_line(&text))).await;
    let out = collect(&mid_with_cap(&server, 4 << 20), "hi").await;
    assert_eq!(error_count(&out), 0);
    assert_eq!(texts(&out), [text]);
    assert!(usage_of(&out).is_some());
}

#[tokio::test]
async fn the_default_cap_still_ends_the_run_on_a_two_mib_event() {
    let server = serve(steps_with(delta_line(&text_for_line(2 << 20)))).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(error_count(&out), 1);
    let message = error_message(&out).unwrap_or_default();
    assert!(message.contains("SSE line over 1048576 bytes"), "{message}");
}
