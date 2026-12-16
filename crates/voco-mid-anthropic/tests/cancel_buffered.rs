mod common;

use common::spec::*;
use common::*;
use voco_core::{CancelTarget, MidOutput, SpecId, TurnId, Usage};

#[tokio::test]
async fn cancel_by_token_drops_deltas_and_done_from_the_same_frame() {
    let late = late_after_token_cancel(&["It ", "is ", "noon."]).await;
    assert!(late.is_empty(), "output after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_turn_message_drops_deltas_and_done_from_the_same_frame() {
    let target = CancelTarget::Turn(TurnId(7));
    let late = late_after_cancel_message(&["It ", "is ", "noon."], target).await;
    assert!(late.is_empty(), "output after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_spec_message_drops_deltas_and_done_from_the_same_frame() {
    let target = CancelTarget::Spec(SpecId(1));
    let late = late_after_cancel_message(&["It ", "is ", "noon."], target).await;
    assert!(late.is_empty(), "output after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_by_token_drops_a_buffered_done() {
    let late = late_after_token_cancel(&["noon."]).await;
    assert!(late.is_empty(), "a Done after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_message_drops_a_buffered_done() {
    let late = late_after_cancel_message(&["noon."], CancelTarget::Turn(TurnId(7))).await;
    assert!(late.is_empty(), "a Done after the cancel: {late:?}");
}

#[tokio::test]
async fn without_a_cancel_the_whole_frame_is_emitted() {
    let server = one_frame_server(&["It ", "is ", "noon."]).await;
    let mid = mid(&server);
    let (_tx, mut stream) = open_run(&mid, final_text(7, QUESTION));
    let first = next(&mut stream).await.expect("first delta").expect("ok");
    assert_eq!(first.kind, MidOutput::TextDelta { text: "It ".into() });

    let late = drain(stream).await;
    assert_eq!(texts(&late), ["is ", "noon."]);
    assert_eq!(usage_of(&late), Some(Usage::new(9, 3)));
    assert_eq!(error_count(&late), 0);
}
