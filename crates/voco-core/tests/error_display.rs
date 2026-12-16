use std::error::Error as StdError;
use std::time::Duration;

use voco_core::{Error, TraceError, TurnId};

fn trace_error() -> TraceError {
    TraceError::TurnEvicted { turn_id: TurnId(7) }
}

#[test]
fn each_variant_has_its_exact_text() {
    assert_eq!(Error::Cancelled.to_string(), "cancelled");
    assert_eq!(
        Error::Unsupported("speculation".into()).to_string(),
        "unsupported: speculation"
    );
    assert_eq!(
        Error::Backend("socket closed".into()).to_string(),
        "backend error: socket closed"
    );
    assert_eq!(
        Error::InvalidTransition("Idle to Speaking".into()).to_string(),
        "invalid transition: Idle to Speaking"
    );
    assert_eq!(
        Error::Trace(trace_error()).to_string(),
        format!("trace error: {}", trace_error())
    );
}

#[test]
fn an_empty_message_keeps_the_prefix() {
    assert_eq!(Error::Backend(String::new()).to_string(), "backend error: ");
    assert_eq!(
        Error::Unsupported(String::new()).to_string(),
        "unsupported: "
    );
}

#[test]
fn a_multi_byte_message_is_printed_unchanged() {
    let text = "ошибка 音声 \u{1F3A4}";
    assert_eq!(
        Error::Backend(text.into()).to_string(),
        format!("backend error: {text}")
    );
}

#[test]
fn trace_error_text_comes_from_the_inner_error() {
    let error = Error::Trace(TraceError::ClockWentBackwards {
        last: Duration::from_millis(5),
        now: Duration::from_millis(3),
    });
    assert!(
        error
            .to_string()
            .starts_with("trace error: clock went backwards")
    );
}

fn fails() -> Result<(), Error> {
    Err(Error::Cancelled)
}

fn propagates() -> Result<(), Box<dyn StdError + Send + Sync>> {
    fails()?;
    Ok(())
}

#[test]
fn question_mark_converts_into_a_boxed_error() {
    let boxed = propagates().unwrap_err();
    assert_eq!(boxed.to_string(), "cancelled");
    assert_eq!(boxed.downcast_ref::<Error>(), Some(&Error::Cancelled));
}

#[test]
fn source_is_the_inner_error_only_for_trace() {
    assert!(Error::Cancelled.source().is_none());
    assert!(Error::Unsupported("x".into()).source().is_none());
    assert!(Error::Backend("x".into()).source().is_none());
    assert!(Error::InvalidTransition("x".into()).source().is_none());

    let error = Error::Trace(trace_error());
    let source = error.source().expect("trace has a source");
    assert_eq!(source.to_string(), trace_error().to_string());
    assert_eq!(source.downcast_ref::<TraceError>(), Some(&trace_error()));
}

#[test]
fn error_stays_clone_and_eq() {
    let error = Error::Backend("x".into());
    assert_eq!(error.clone(), error);
    assert_ne!(error, Error::Cancelled);
}
