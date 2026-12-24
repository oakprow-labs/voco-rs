//! What the `stop_reason` of a reply does to its end.
#![allow(clippy::panic)]

mod common;

use common::*;
use voco_core::{Event, MidOutput, Usage};
use voco_test_sse::Step;

const REFUSED: &str = "the model refused to answer (stop_reason refusal)";

/// The event with the reason, `details` being the value of `stop_details`.
fn stop(reason: &str, details: &str) -> Step {
    event(
        "message_delta",
        &format!(
            r#"{{"type":"message_delta","delta":{{"stop_reason":{reason},"stop_sequence":null,"stop_details":{details}}},"usage":{{"output_tokens":2}}}}"#
        ),
    )
}

/// A reply of `text`, or of no block at all, that ends with these events.
async fn reply_to(text: Option<&str>, end: Vec<Step>) -> Vec<Out> {
    let mut steps = vec![start(3)];
    steps.extend(
        text.into_iter()
            .flat_map(|text| [block_start(), chunk(text)]),
    );
    steps.extend(end);
    collect(&mid(&serve(steps).await), "hi").await
}

fn last_error(out: &[Out]) -> &str {
    match out.last() {
        Some(Ok(Event {
            kind: MidOutput::Error { message },
            ..
        })) => message,
        other => panic!("expected Error last, got {other:?}"),
    }
}

#[tokio::test]
async fn a_refused_reply_ends_in_an_error_that_names_the_reason() {
    let whole = r#"{"type":"refusal","category":"cyber","explanation":"It could do harm."}"#;
    let no_category = r#"{"type":"refusal","category":null,"explanation":"It could do harm."}"#;
    let no_explanation = r#"{"type":"refusal","category":"cyber","explanation":null}"#;
    let neither = r#"{"type":"refusal","category":null,"explanation":null}"#;
    for (details, why) in [
        (whole, ": cyber: It could do harm."),
        (no_category, ": It could do harm."),
        (no_explanation, ": cyber"),
        (neither, ""),
        ("null", ""),
    ] {
        for text in [None, Some("You should")] {
            let out = reply_to(text, vec![stop(r#""refusal""#, details), done()]).await;
            assert_eq!(texts(&out), Vec::from_iter(text), "{details}");
            assert_eq!(last_error(&out), format!("{REFUSED}{why}"));
            assert_eq!(error_count(&out), 1);
            assert_eq!(usage_of(&out), None);
        }
    }
}

#[tokio::test]
async fn a_refusal_is_reported_though_the_stream_does_not_end() {
    for end in [vec![], vec![Step::WaitForClose]] {
        let end = [vec![stop(r#""refusal""#, "null")], end].concat();
        assert_eq!(last_error(&reply_to(Some("You"), end).await), REFUSED);
    }
}

/// A reply that reached a length limit too: an error would drop speech that has not been played.
#[tokio::test]
async fn any_other_reason_ends_the_reply_in_done() {
    for reason in [
        r#""end_turn""#,
        r#""stop_sequence""#,
        r#""max_tokens""#,
        r#""model_context_window_exceeded""#,
        r#""a reason that is new""#,
        "null",
    ] {
        for text in [None, Some("You should")] {
            let out = reply_to(text, vec![stop(reason, "null"), done()]).await;
            assert_eq!(texts(&out), Vec::from_iter(text), "{reason}");
            assert_eq!(usage_of(&out), Some(Usage::new(3, 2)), "{reason}");
            assert_eq!(error_count(&out), 0, "{reason}");
        }
    }
}
