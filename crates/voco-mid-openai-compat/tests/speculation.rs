mod common;

use std::time::{Duration, Instant};

use common::*;
use futures::SinkExt;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use voco_core::{
    CancelTarget, CancelToken, Event, EventStream, Mid, MidInput, MidOutput, SpecId,
    SpeculationAction, SpeculationConfig, SpeculationOutcome, Speculator, SttEvent, TextKind,
    TurnId, Usage,
};
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};
use voco_test_sse::{FakeServer, Script, Step};

const QUESTION: &str = "what time is it";

fn speculating_mid(server: &FakeServer) -> OpenAiCompatMid {
    let config =
        OpenAiCompatConfig::new(format!("{}/v1", server.url()), "test-model").can_speculate(true);
    OpenAiCompatMid::new(config).expect("build")
}

fn speculative(turn: u64, text: &str) -> Event<MidInput> {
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

fn final_text(turn: u64, text: &str) -> Event<MidInput> {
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

fn discard(turn: u64, spec: u64) -> Event<MidInput> {
    Event::new(
        TurnId(turn),
        1,
        MidInput::Cancel(CancelTarget::Spec(SpecId(spec))),
    )
}

fn answer() -> Vec<Step> {
    vec![
        chunk("It is "),
        chunk("noon."),
        Step::send(
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":3}}\n\n",
        ),
        done(),
    ]
}

async fn serve_each(scripts: Vec<Vec<Step>>) -> FakeServer {
    FakeServer::start_each(scripts.into_iter().map(Script::sse).collect())
        .await
        .expect("server")
}

async fn drain(stream: EventStream<MidOutput>) -> Vec<Out> {
    tokio::time::timeout(Duration::from_secs(5), stream.collect())
        .await
        .expect("stream did not end")
}

async fn run_one(mid: &OpenAiCompatMid, event: Event<MidInput>) -> Vec<Out> {
    drain(mid.run(input(vec![event]), CancelToken::new())).await
}

fn open_run(
    mid: &OpenAiCompatMid,
    first: Event<MidInput>,
) -> (UnboundedSender<Event<MidInput>>, EventStream<MidOutput>) {
    let (tx, rx) = futures::channel::mpsc::unbounded();
    tx.unbounded_send(first).expect("send");
    (tx, mid.run(rx.boxed(), CancelToken::new()))
}

async fn next(stream: &mut EventStream<MidOutput>) -> Option<Out> {
    tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("timed out waiting for the stream")
}

fn kinds(out: &[Out]) -> Vec<MidOutput> {
    out.iter()
        .map(|e| e.as_ref().expect("ok").kind.clone())
        .collect()
}

fn assert_closed_within_100ms(cancelled_at: Instant, closed_at: Option<Instant>) {
    let closed_at = closed_at.expect("server saw the close");
    let after = closed_at.saturating_duration_since(cancelled_at);
    assert!(after < Duration::from_millis(100), "closed after {after:?}");
}

#[tokio::test]
async fn speculation_is_off_by_default() {
    let server = serve(vec![done()]).await;
    let config = OpenAiCompatConfig::new(format!("{}/v1", server.url()), "test-model");
    assert!(!config.can_speculate);
    assert!(!mid(&server).capabilities().can_speculate);
}

#[tokio::test]
async fn can_speculate_option_declares_the_capability() {
    let server = serve(vec![done()]).await;
    let mid = speculating_mid(&server);
    assert!(mid.config().can_speculate);
    let caps = mid.capabilities();
    assert!(caps.can_speculate && caps.takes_text && caps.emits_text);
    let off = OpenAiCompatConfig::new(server.url(), "m")
        .can_speculate(true)
        .can_speculate(false);
    assert!(!off.can_speculate);
}

#[tokio::test]
async fn non_speculative_partial_still_makes_no_request() {
    let server = serve(vec![done()]).await;
    let mid = speculating_mid(&server);
    let partial = Event::new(
        TurnId(7),
        0,
        MidInput::UserText {
            kind: TextKind::Partial,
            text: QUESTION.into(),
            speculative: false,
        },
    );
    assert!(run_one(&mid, partial).await.is_empty());
    assert!(server.request().await.is_none());
}

#[tokio::test]
async fn promoted_speculation_equals_the_answer_to_the_final_text() {
    let server = serve_each(vec![answer(), answer()]).await;
    let mid = speculating_mid(&server);

    let spec = run_one(&mid, speculative(7, QUESTION)).await;
    let normal = run_one(&mid, final_text(7, QUESTION)).await;

    assert_eq!(kinds(&spec), kinds(&normal));
    assert_eq!(texts(&spec), ["It is ", "noon."]);
    assert_eq!(usage_of(&spec), Some(Usage::new(9, 3)));
    let spec_req = server.request_nth(0).await.expect("speculative request");
    let normal_req = server.request_nth(1).await.expect("final request");
    assert_eq!(spec_req.path, normal_req.path);
    assert_eq!(spec_req.body, normal_req.body);
    let body: serde_json::Value = serde_json::from_str(&spec_req.body).expect("json");
    assert_eq!(
        body["messages"],
        serde_json::json!([{"role": "user", "content": QUESTION}])
    );
}

#[tokio::test]
async fn discard_before_the_first_token_closes_within_100ms_and_yields_nothing() {
    let server = serve_each(vec![
        vec![Step::wait_ms(3000), chunk("late"), done()],
        answer(),
    ])
    .await;
    let mid = speculating_mid(&server);
    let (mut tx, mut stream) = open_run(&mid, speculative(7, QUESTION));
    let driver = tokio::spawn(async move { next(&mut stream).await });
    server.request_nth(0).await.expect("request arrived");

    let cancelled_at = Instant::now();
    tx.send(discard(7, 1)).await.expect("send");
    assert_closed_within_100ms(cancelled_at, server.closed_at_nth(0).await);
    assert!(driver.await.expect("join").is_none());

    let next_turn = run_one(&mid, final_text(8, "what day is it")).await;
    assert_eq!(texts(&next_turn), ["It is ", "noon."]);
    assert!(
        next_turn
            .iter()
            .all(|e| e.as_ref().expect("ok").turn_id == TurnId(8))
    );
}

#[tokio::test]
async fn discard_mid_stream_by_token_closes_within_100ms_and_stops_output() {
    let server = serve_each(vec![vec![chunk("It"), Step::WaitForClose], answer()]).await;
    let mid = speculating_mid(&server);
    let token = CancelToken::new();
    let mut stream = mid.run(input(vec![speculative(7, QUESTION)]), token.clone());
    let first = next(&mut stream).await.expect("first delta").expect("ok");
    assert_eq!(first.kind, MidOutput::TextDelta { text: "It".into() });

    let cancelled_at = Instant::now();
    token.cancel();
    let driver = tokio::spawn(async move { drain(stream).await });
    assert_closed_within_100ms(cancelled_at, server.closed_at_nth(0).await);
    assert!(driver.await.expect("join").is_empty());

    let next_turn = run_one(&mid, final_text(8, QUESTION)).await;
    assert_eq!(texts(&next_turn), ["It is ", "noon."]);
    assert_eq!(error_count(&next_turn), 0);
}

#[tokio::test]
async fn discard_mid_stream_by_cancel_message_closes_within_100ms() {
    let server = serve(vec![chunk("It"), Step::WaitForClose]).await;
    let mid = speculating_mid(&server);
    let (mut tx, mut stream) = open_run(&mid, speculative(7, QUESTION));
    assert!(next(&mut stream).await.is_some());

    let cancelled_at = Instant::now();
    tx.send(discard(7, 1)).await.expect("send");
    let driver = tokio::spawn(async move { drain(stream).await });
    assert_closed_within_100ms(cancelled_at, server.closed_at().await);
    assert!(driver.await.expect("join").is_empty());
}

#[tokio::test]
async fn discard_after_completion_is_a_noop_and_the_next_turn_is_clean() {
    let server = serve_each(vec![vec![chunk("old "), chunk("answer"), done()], answer()]).await;
    let mid = speculating_mid(&server);
    let (mut tx, mut stream) = open_run(&mid, speculative(7, "what time"));
    let mut spec = vec![];
    while let Some(item) = next(&mut stream).await {
        spec.push(item);
    }
    assert_eq!(texts(&spec), ["old ", "answer"]);
    assert!(usage_of(&spec).is_some());
    let _ = tx.send(discard(7, 1)).await;
    assert!(next(&mut stream).await.is_none());

    let next_turn = run_one(&mid, final_text(7, QUESTION)).await;
    assert_eq!(texts(&next_turn), ["It is ", "noon."]);
    assert_eq!(error_count(&next_turn), 0);
    let seqs: Vec<u64> = next_turn
        .iter()
        .map(|e| e.as_ref().expect("ok").seq)
        .collect();
    assert_eq!(seqs, [0, 1, 2]);
}

#[tokio::test]
async fn second_of_two_back_to_back_speculations_is_promoted_alone() {
    let server = serve_each(vec![vec![chunk("first"), Step::WaitForClose], answer()]).await;
    let mid = speculating_mid(&server);

    let (mut tx, mut first) = open_run(&mid, speculative(7, "what time"));
    assert!(next(&mut first).await.is_some());
    tx.send(discard(7, 1)).await.expect("send");
    let first_late = drain(first).await;
    assert!(first_late.is_empty(), "{first_late:?}");

    let second = run_one(&mid, speculative(7, QUESTION)).await;
    assert_eq!(texts(&second), ["It is ", "noon."]);
    assert_eq!(error_count(&second), 0);
    let first_req = server.request_nth(0).await.expect("first request");
    let second_req = server.request_nth(1).await.expect("second request");
    assert!(first_req.body.contains("\"what time\""));
    assert!(second_req.body.contains(&format!("\"{QUESTION}\"")));
}

fn speculator() -> Speculator {
    let caps = OpenAiCompatConfig::new("http://127.0.0.1:1/v1", "m").can_speculate(true);
    let caps = OpenAiCompatMid::new(caps).expect("build").capabilities();
    Speculator::new(SpeculationConfig::default().enabled(true), &caps)
}

fn start_speculation(speculator: &mut Speculator, spec: SpecId) -> MidInput {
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

#[tokio::test]
async fn failed_speculation_restarts_on_the_final_without_surfacing_its_error() {
    let server = FakeServer::start_each(vec![
        Script::status(500, "{\"error\":{\"message\":\"overloaded\"}}"),
        Script::sse(answer()),
    ])
    .await
    .expect("server");
    let mid = speculating_mid(&server);
    let mut speculator = speculator();
    let spec = SpecId(1);
    let input = start_speculation(&mut speculator, spec);

    let failed = drain(mid.run(
        futures::stream::iter([Event::new(TurnId(7), 0, input)]).boxed(),
        CancelToken::new(),
    ))
    .await;
    assert_eq!(error_count(&failed), 1);
    for event in &failed {
        let tts = speculator
            .mid_output(spec, &event.as_ref().expect("ok").kind)
            .expect("an unpromoted error is not the turn's error");
        assert!(tts.is_empty());
    }

    let outcome = speculator
        .end_of_turn(Duration::from_secs(1), QUESTION)
        .expect("end of turn");
    let SpeculationOutcome::Restart { cancel, input } = outcome else {
        panic!("a failed speculation must not be promoted: {outcome:?}");
    };
    assert_eq!(cancel, Some(spec));
    let answer = run_one(&mid, Event::new(TurnId(7), 0, input)).await;
    assert_eq!(texts(&answer), ["It is ", "noon."]);
    assert_eq!(error_count(&answer), 0);
}

#[tokio::test]
async fn successful_speculation_is_promoted_by_the_speculator() {
    let server = serve(answer()).await;
    let mid = speculating_mid(&server);
    let mut speculator = speculator();
    let spec = SpecId(1);
    let input = start_speculation(&mut speculator, spec);

    let out = drain(mid.run(
        futures::stream::iter([Event::new(TurnId(7), 0, input)]).boxed(),
        CancelToken::new(),
    ))
    .await;
    for event in &out {
        let tts = speculator
            .mid_output(spec, &event.as_ref().expect("ok").kind)
            .expect("mid output");
        assert!(tts.is_empty(), "speculative output leaked: {tts:?}");
    }
    let outcome = speculator
        .end_of_turn(Duration::from_secs(1), "What time is it?")
        .expect("end of turn");
    assert!(
        matches!(outcome, SpeculationOutcome::Promote { spec_id, .. } if spec_id == spec),
        "{outcome:?}"
    );
    assert_eq!(speculator.stats().hits, 1);
}
