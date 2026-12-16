mod common;

use std::time::Duration;

use common::*;
use futures::channel::mpsc::UnboundedSender;
use futures::{SinkExt, StreamExt};
use voco_core::{
    CancelTarget, CancelToken, Event, EventStream, Mid, MidInput, MidOutput, SpecId, TurnId,
};
use voco_test_sse::{FakeServer, Step};

async fn one_frame_server(deltas: &[&str]) -> FakeServer {
    serve(vec![one_frame(reply(deltas, 9, 3)), Step::WaitForClose]).await
}

fn open_run(
    mid: &voco_mid_anthropic::AnthropicMid,
    token: CancelToken,
) -> (UnboundedSender<Event<MidInput>>, EventStream<MidOutput>) {
    let (tx, rx) = futures::channel::mpsc::unbounded();
    tx.unbounded_send(user_text("what time is it"))
        .expect("send");
    (tx, mid.run(rx.boxed(), token))
}

async fn first_delta(stream: &mut EventStream<MidOutput>) -> String {
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("timed out")
        .expect("first event")
        .expect("ok");
    match first.kind {
        MidOutput::TextDelta { text } => text,
        other => panic!("expected a delta, got {other:?}"),
    }
}

async fn rest(stream: EventStream<MidOutput>) -> Vec<Out> {
    tokio::time::timeout(Duration::from_secs(5), stream.collect())
        .await
        .expect("stream did not end")
}

fn cancel_message(target: CancelTarget) -> Event<MidInput> {
    Event::new(TurnId(7), 1, MidInput::Cancel(target))
}

#[tokio::test]
async fn cancel_by_token_drops_deltas_and_done_from_the_same_frame() {
    let server = one_frame_server(&["It ", "is ", "noon."]).await;
    let mid = mid(&server);
    let token = CancelToken::new();
    let (_tx, mut stream) = open_run(&mid, token.clone());
    assert_eq!(first_delta(&mut stream).await, "It ");

    token.cancel();
    let late = rest(stream).await;
    assert!(late.is_empty(), "output after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_turn_message_drops_deltas_and_done_from_the_same_frame() {
    let server = one_frame_server(&["It ", "is ", "noon."]).await;
    let mid = mid(&server);
    let (mut tx, mut stream) = open_run(&mid, CancelToken::new());
    assert_eq!(first_delta(&mut stream).await, "It ");

    tx.send(cancel_message(CancelTarget::Turn(TurnId(7))))
        .await
        .expect("send");
    let late = rest(stream).await;
    assert!(late.is_empty(), "output after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_spec_message_drops_deltas_and_done_from_the_same_frame() {
    let server = one_frame_server(&["It ", "is ", "noon."]).await;
    let mid = mid(&server);
    let (mut tx, mut stream) = open_run(&mid, CancelToken::new());
    assert_eq!(first_delta(&mut stream).await, "It ");

    tx.send(cancel_message(CancelTarget::Spec(SpecId(1))))
        .await
        .expect("send");
    let late = rest(stream).await;
    assert!(late.is_empty(), "output after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_by_token_drops_a_buffered_done() {
    let server = one_frame_server(&["noon."]).await;
    let mid = mid(&server);
    let token = CancelToken::new();
    let (_tx, mut stream) = open_run(&mid, token.clone());
    assert_eq!(first_delta(&mut stream).await, "noon.");

    token.cancel();
    let late = rest(stream).await;
    assert!(late.is_empty(), "a Done after the cancel: {late:?}");
}

#[tokio::test]
async fn cancel_message_drops_a_buffered_done() {
    let server = one_frame_server(&["noon."]).await;
    let mid = mid(&server);
    let (mut tx, mut stream) = open_run(&mid, CancelToken::new());
    assert_eq!(first_delta(&mut stream).await, "noon.");

    tx.send(cancel_message(CancelTarget::Turn(TurnId(7))))
        .await
        .expect("send");
    let late = rest(stream).await;
    assert!(late.is_empty(), "a Done after the cancel: {late:?}");
}

#[tokio::test]
async fn without_a_cancel_the_whole_frame_is_emitted() {
    let server = one_frame_server(&["It ", "is ", "noon."]).await;
    let mid = mid(&server);
    let (_tx, mut stream) = open_run(&mid, CancelToken::new());
    assert_eq!(first_delta(&mut stream).await, "It ");

    let late = rest(stream).await;
    assert_eq!(texts(&late), ["is ", "noon."]);
    assert!(usage_of(&late).is_some());
    assert_eq!(error_count(&late), 0);
}
