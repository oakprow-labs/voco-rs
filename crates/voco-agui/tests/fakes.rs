mod common;

use common::{assert_valid_stream, json, types};
use futures::executor::block_on;
use futures::{StreamExt, stream};
use voco_agui::{AguiEvent, AguiMapper};
use voco_core::{
    CancelToken, EchoMid, Event, Mid, MidInput, MidOutput, ScriptedTts, TextKind, Tts, TtsInput,
    TtsOutput, TurnId,
};

fn mid_events(turn: TurnId, text: &str) -> Vec<Event<MidOutput>> {
    let input = stream::iter([Event::new(
        turn,
        0,
        MidInput::UserText {
            kind: TextKind::Final,
            text: text.to_owned(),
            speculative: false,
        },
    )])
    .boxed();
    block_on(
        EchoMid::new()
            .run(input, CancelToken::new())
            .collect::<Vec<_>>(),
    )
    .into_iter()
    .map(Result::unwrap)
    .collect()
}

fn tts_events(mid: &[Event<MidOutput>]) -> Vec<Event<TtsOutput>> {
    let inputs: Vec<_> = mid
        .iter()
        .filter_map(|event| match &event.kind {
            MidOutput::TextDelta { text } => Some(TtsInput::Text {
                delta: text.clone(),
            }),
            MidOutput::Done { .. } => Some(TtsInput::Flush),
            _ => None,
        })
        .enumerate()
        .map(|(seq, kind)| Event::new(mid[0].turn_id, seq as u64, kind))
        .collect();
    block_on(
        ScriptedTts::new()
            .run(stream::iter(inputs).boxed(), CancelToken::new())
            .collect::<Vec<_>>(),
    )
    .into_iter()
    .map(Result::unwrap)
    .collect()
}

fn turn(m: &mut AguiMapper, id: u64, text: &str, interrupt_after_audio: bool) -> Vec<AguiEvent> {
    let turn = TurnId(id);
    let mid = mid_events(turn, text);
    let tts = tts_events(&mid);
    let mut out = m.start_turn(turn);
    for event in &mid {
        out.extend(m.mid(event));
    }
    for event in &tts {
        out.extend(m.tts(event));
        if interrupt_after_audio && matches!(event.kind, TtsOutput::Audio { .. }) {
            out.extend(m.cancel_turn(turn));
        }
    }
    out
}

#[test]
fn a_completed_turn_from_the_fakes_is_a_valid_run() {
    let mut m = AguiMapper::new("s0");
    let events = turn(&mut m, 0, "hello", false);
    assert_valid_stream(&json(&events));
    assert_eq!(
        types(&events),
        [
            "RUN_STARTED",
            "TEXT_MESSAGE_START",
            "TEXT_MESSAGE_CONTENT",
            "TEXT_MESSAGE_END",
            "RUN_FINISHED"
        ]
    );
    assert_eq!(json(&events)[2]["delta"], "echo: hello");
    assert_eq!(json(&events)[4]["outcome"]["type"], "success");
}

#[test]
fn an_interrupted_turn_from_the_fakes_is_a_valid_cancelled_run() {
    let mut m = AguiMapper::new("s0");
    let mut events = turn(&mut m, 0, "hello", false);
    events.extend(turn(&mut m, 1, "tell me more", true));
    events.extend(turn(&mut m, 2, "ok", false));
    let values = json(&events);
    assert_valid_stream(&values);
    let finished: Vec<_> = values
        .iter()
        .filter(|event| event["type"] == "RUN_FINISHED")
        .map(|event| (event["runId"].clone(), event["outcome"]["type"].clone()))
        .collect();
    assert_eq!(
        finished,
        [
            ("turn-0".into(), "success".into()),
            ("turn-1".into(), "cancelled".into()),
            ("turn-2".into(), "success".into()),
        ]
    );
    assert!(values.iter().all(|event| event["type"] != "RUN_ERROR"));
}
