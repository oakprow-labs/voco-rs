use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use futures::{SinkExt, StreamExt};
use voco_core::{
    CancelTarget, CancelToken, Event, EventStream, Mid, MidInput, MidOutput, SpecId,
    SpeculationAction, SpeculationConfig, Speculator, SttEvent, TextKind, TurnId,
};
use voco_mid_anthropic::{AnthropicConfig, AnthropicMid};
use voco_test_sse::{FakeServer, Script, Step};

use super::{Out, input, mid, one_frame, reply, serve};

pub const QUESTION: &str = "what time is it";

pub fn speculating_mid(server: &FakeServer) -> AnthropicMid {
    let config = AnthropicConfig::new(server.url(), "test-model").can_speculate(true);
    AnthropicMid::new(config).expect("build")
}

pub fn text_event(turn: u64, kind: TextKind, text: &str, speculative: bool) -> Event<MidInput> {
    Event::new(
        TurnId(turn),
        0,
        MidInput::UserText {
            kind,
            text: text.into(),
            speculative,
        },
    )
}

pub fn speculative(turn: u64, text: &str) -> Event<MidInput> {
    text_event(turn, TextKind::Partial, text, true)
}

pub fn final_text(turn: u64, text: &str) -> Event<MidInput> {
    text_event(turn, TextKind::Final, text, false)
}

pub fn discard(turn: u64, spec: u64) -> Event<MidInput> {
    Event::new(
        TurnId(turn),
        1,
        MidInput::Cancel(CancelTarget::Spec(SpecId(spec))),
    )
}

pub fn answer() -> Vec<Step> {
    reply(&["It is ", "noon."], 9, 3)
}

pub async fn serve_each(scripts: Vec<Vec<Step>>) -> FakeServer {
    FakeServer::start_each(scripts.into_iter().map(Script::sse).collect())
        .await
        .expect("server")
}

pub async fn drain(stream: EventStream<MidOutput>) -> Vec<Out> {
    tokio::time::timeout(Duration::from_secs(5), stream.collect())
        .await
        .expect("stream did not end")
}

pub async fn run_one(mid: &AnthropicMid, event: Event<MidInput>) -> Vec<Out> {
    drain(mid.run(input(vec![event]), CancelToken::new())).await
}

pub fn open_run(
    mid: &AnthropicMid,
    first: Event<MidInput>,
) -> (UnboundedSender<Event<MidInput>>, EventStream<MidOutput>) {
    let (tx, rx) = futures::channel::mpsc::unbounded();
    tx.unbounded_send(first).expect("send");
    (tx, mid.run(rx.boxed(), CancelToken::new()))
}

pub async fn next(stream: &mut EventStream<MidOutput>) -> Option<Out> {
    tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("timed out waiting for the stream")
}

pub fn kinds(out: &[Out]) -> Vec<MidOutput> {
    out.iter()
        .map(|e| e.as_ref().expect("ok").kind.clone())
        .collect()
}

pub fn assert_closed_within_100ms(cancelled_at: Instant, closed_at: Option<Instant>) {
    let closed_at = closed_at.expect("server saw the close");
    let after = closed_at.saturating_duration_since(cancelled_at);
    assert!(after < Duration::from_millis(100), "closed after {after:?}");
}

pub fn speculator() -> Speculator {
    let config = AnthropicConfig::new("http://127.0.0.1:1", "m").can_speculate(true);
    let caps = AnthropicMid::new(config).expect("build").capabilities();
    Speculator::new(SpeculationConfig::default().enabled(true), &caps)
}

pub fn start_speculation(speculator: &mut Speculator, spec: SpecId) -> MidInput {
    let partial = SttEvent::Partial {
        text: QUESTION.into(),
        stable_prefix_len: QUESTION.len(),
    };
    let mut actions = speculator.observe(Duration::ZERO, &partial);
    actions.extend(speculator.observe(Duration::ZERO, &SttEvent::EndOfTurnHint { p: 0.9 }));
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, SpeculationAction::Start { .. })),
        "{actions:?}"
    );
    speculator.start(Duration::ZERO, spec).expect("start")
}

pub async fn one_frame_server(deltas: &[&str]) -> FakeServer {
    serve(vec![one_frame(reply(deltas, 9, 3)), Step::WaitForClose]).await
}

pub fn delta(text: &str) -> MidOutput {
    MidOutput::TextDelta { text: text.into() }
}

pub fn cancel_message(target: CancelTarget) -> Event<MidInput> {
    Event::new(TurnId(7), 1, MidInput::Cancel(target))
}

pub async fn late_after_token_cancel(deltas: &[&str]) -> Vec<Out> {
    let server = one_frame_server(deltas).await;
    let mid = mid(&server);
    let token = CancelToken::new();
    let mut stream = mid.run(input(vec![final_text(7, QUESTION)]), token.clone());
    let first = next(&mut stream).await.expect("first delta").expect("ok");
    assert_eq!(first.kind, delta(deltas[0]));

    token.cancel();
    drain(stream).await
}

pub async fn late_after_cancel_message(deltas: &[&str], target: CancelTarget) -> Vec<Out> {
    let server = one_frame_server(deltas).await;
    let mid = mid(&server);
    let (mut tx, mut stream) = open_run(&mid, final_text(7, QUESTION));
    let first = next(&mut stream).await.expect("first delta").expect("ok");
    assert_eq!(first.kind, delta(deltas[0]));

    tx.send(cancel_message(target)).await.expect("send");
    drain(stream).await
}
