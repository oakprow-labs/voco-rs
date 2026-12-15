use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use voco_core::{
    CancelToken, Event, Mid, MidInput, MidOutput, ScriptedMid, TextKind, TurnId, Usage,
};

fn reply(text: &str) -> Vec<String> {
    vec!["You said ".into(), text.into(), ".".into()]
}

fn user_text(kind: TextKind, text: &str, speculative: bool) -> MidInput {
    MidInput::UserText {
        kind,
        text: text.into(),
        speculative,
    }
}

fn outputs(mid: &ScriptedMid, input: Vec<MidInput>, cancel: CancelToken) -> Vec<MidOutput> {
    let events = input
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(TurnId(3), seq, kind));
    block_on(
        mid.run(stream::iter(events).boxed(), cancel)
            .collect::<Vec<_>>(),
    )
    .into_iter()
    .map(|event| event.map(|event| event.kind))
    .collect::<Result<_, _>>()
    .unwrap_or_default()
}

fn expected(text: &str) -> Vec<MidOutput> {
    let mut out: Vec<MidOutput> = reply(text)
        .into_iter()
        .map(|text| MidOutput::TextDelta { text })
        .collect();
    out.push(MidOutput::Done {
        usage: Usage::new(0, 3),
    });
    out
}

#[test]
fn declares_a_text_mid_that_can_speculate() {
    let caps = ScriptedMid::new(reply).capabilities();
    assert!(caps.takes_text && caps.emits_text && caps.can_speculate);
    assert!(!caps.takes_audio && !caps.emits_audio);
}

#[test]
fn answers_final_and_speculative_text_with_its_script_and_counts_deltas_as_tokens() {
    let mid = ScriptedMid::new(reply);
    assert_eq!(
        outputs(
            &mid,
            vec![user_text(TextKind::Final, "hi", false)],
            CancelToken::new()
        ),
        expected("hi")
    );
    assert_eq!(
        outputs(
            &mid,
            vec![user_text(TextKind::Partial, "hey", true)],
            CancelToken::new()
        ),
        expected("hey")
    );
}

#[test]
fn ignores_a_partial_that_is_not_speculative() {
    let mid = ScriptedMid::new(reply);
    assert_eq!(
        outputs(
            &mid,
            vec![user_text(TextKind::Partial, "hey", false)],
            CancelToken::new()
        ),
        vec![]
    );
}

#[test]
fn logs_every_input_it_receives() {
    let mid = ScriptedMid::new(reply);
    outputs(
        &mid,
        vec![
            user_text(TextKind::Partial, "hey", true),
            MidInput::Interrupted {
                heard_text: String::new(),
            },
        ],
        CancelToken::new(),
    );
    outputs(
        &mid,
        vec![user_text(TextKind::Final, "hi", false)],
        CancelToken::new(),
    );
    assert_eq!(
        mid.requests(),
        vec![
            user_text(TextKind::Partial, "hey", true),
            MidInput::Interrupted {
                heard_text: String::new(),
            },
            user_text(TextKind::Final, "hi", false),
        ]
    );
}

#[test]
fn a_cancelled_token_ends_the_stream() {
    let mid = ScriptedMid::new(reply);
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        outputs(&mid, vec![user_text(TextKind::Final, "hi", false)], cancel),
        vec![]
    );
}
