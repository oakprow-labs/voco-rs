//! What the `finish_reason` of a reply does to its end.
#![allow(clippy::panic)]

mod common;

use common::*;
use voco_core::{Event, MidOutput, Usage};
use voco_test_sse::Step;

const FILTERED: &str =
    "the server's content filter stopped the reply (finish_reason content_filter)";

/// The last chunk of the reply, with the reason.
fn finish(reason: &str, delta: &str) -> Step {
    Step::send(&format!(
        "data: {{\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{reason}}}],\"usage\":null}}\n\n"
    ))
}

fn usage() -> Step {
    Step::send("data: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n")
}

/// A reply of `text`, or of none, that ends with these chunks.
async fn reply_to(text: Option<&str>, end: Vec<Step>) -> Vec<Out> {
    let mut steps = Vec::from_iter(text.map(chunk));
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
async fn a_filtered_reply_ends_in_an_error_that_names_the_reason() {
    for text in [None, Some("You should")] {
        // Some servers put the reason into the chunk with the last text.
        for delta in ["{}", r#"{"content":" never"}"#] {
            let end = vec![finish(r#""content_filter""#, delta), usage(), done()];
            let out = reply_to(text, end).await;
            assert_eq!(texts(&out), Vec::from_iter(text), "{delta}");
            assert_eq!(last_error(&out), FILTERED);
            assert_eq!(error_count(&out), 1);
            assert_eq!(usage_of(&out), None);
        }
    }
}

#[tokio::test]
async fn a_filtered_reply_is_reported_though_the_stream_does_not_end() {
    for end in [vec![], vec![Step::WaitForClose]] {
        let end = [vec![finish(r#""content_filter""#, "{}")], end].concat();
        assert_eq!(last_error(&reply_to(Some("You"), end).await), FILTERED);
    }
}

/// A reply that reached a length limit too: an error would drop speech that has not been played.
#[tokio::test]
async fn any_other_reason_ends_the_reply_in_done() {
    for reason in [
        r#""stop""#,
        r#""length""#,
        r#""tool_calls""#,
        r#""a reason that is new""#,
        "null",
    ] {
        for text in [None, Some("You should")] {
            let out = reply_to(text, vec![finish(reason, "{}"), usage(), done()]).await;
            assert_eq!(texts(&out), Vec::from_iter(text), "{reason}");
            assert_eq!(usage_of(&out), Some(Usage::new(3, 2)), "{reason}");
            assert_eq!(error_count(&out), 0, "{reason}");
        }
    }
}
