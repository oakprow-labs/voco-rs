use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use futures::{SinkExt, StreamExt};
use voco_core::{
    CancelTarget, CancelToken, Event, EventStream, Mid, MidInput, MidOutput, SpecId,
    SpeculationAction, SpeculationConfig, Speculator, SttEvent, TextKind, TurnId,
};
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};
use voco_test_sse::{FakeServer, Script, Step};

use super::{Out, chunk, done, input, mid, serve};

pub const QUESTION: &str = "what time is it";

pub fn speculating_mid(server: &FakeServer) -> OpenAiCompatMid {
    let config =
        OpenAiCompatConfig::new(format!("{}/v1", server.url()), "test-model").can_speculate(true);
    OpenAiCompatMid::new(config).expect("build")
}

pub fn speculative(turn: u64, text: &str) -> Event<MidInput> {
    Event::new(
        TurnId(turn),
        0,
        MidInput::UserText {
            kind: TextKind::Partial,
            text: text.into(),
            speculative: true,
        },
    )
}

pub fn final_text(turn: u64, text: &str) -> Event<MidInput> {
    Event::new(
        TurnId(turn),
        0,
        MidInput::UserText {
            kind: TextKind::Final,
            text: text.into(),
            speculative: false,
        },
    )
}

pub fn discard(turn: u64, spec: u64) -> Event<MidInput> {
    Event::new(
        TurnId(turn),
        1,
        MidInput::Cancel(CancelTarget::Spec(SpecId(spec))),
    )
}

pub fn answer() -> Vec<Step> {
    vec![
        chunk("It is "),
        chunk("noon."),
        Step::send(
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":3}}\n\n",
        ),
        done(),
    ]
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

pub async fn run_one(mid: &OpenAiCompatMid, event: Event<MidInput>) -> Vec<Out> {
    drain(mid.run(input(vec![event]), CancelToken::new())).await
}

pub fn open_run(
    mid: &OpenAiCompatMid,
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
    let caps = OpenAiCompatConfig::new("http://127.0.0.1:1/v1", "m").can_speculate(true);
    let caps = OpenAiCompatMid::new(caps).expect("build").capabilities();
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

pub fn one_frame(deltas: &[&str]) -> Step {
    let mut text = String::new();
    for delta in deltas {
        text.push_str(&format!(
            "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":{}}}}}]}}\n\n",
            serde_json::to_string(delta).expect("json")
        ));
    }
    text.push_str(
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":3}}\n\n",
    );
    text.push_str("data: [DONE]\n\n");
    Step::send(&text)
}

pub async fn one_frame_server(deltas: &[&str]) -> FakeServer {
    serve(vec![one_frame(deltas), Step::WaitForClose]).await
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
