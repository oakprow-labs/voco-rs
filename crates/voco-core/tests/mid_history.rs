use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use voco_core::{
    CancelToken, EchoMid, Error, Event, History, HistoryEntry, Mid, MidInput, MidOutput,
    ScriptedMid, TextKind, TurnId, Usage,
};

fn earlier() -> MidInput {
    let mut history = History::new();
    history.push(HistoryEntry::user("hi"));
    history.push(HistoryEntry::interrupted_agent("Hello"));
    MidInput::History(history)
}

fn question() -> MidInput {
    MidInput::UserText {
        kind: TextKind::Final,
        text: "how are you".into(),
        speculative: false,
    }
}

fn outputs(mid: &dyn Mid, input: Vec<MidInput>) -> Result<Vec<MidOutput>, Error> {
    let events = input
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(TurnId(3), seq, kind));
    let output = mid.run(stream::iter(events).boxed(), CancelToken::new());
    let events = block_on(output.collect::<Vec<_>>()).into_iter();
    events.map(|event| event.map(|event| event.kind)).collect()
}

#[test]
fn the_fake_middles_answer_the_text_and_not_the_history() {
    let echo = vec![
        MidOutput::TextDelta {
            text: "echo: how are you".into(),
        },
        MidOutput::Done {
            usage: Usage::default(),
        },
    ];
    let answer = outputs(&EchoMid::new(), vec![earlier(), question()]);
    assert_eq!(answer, Ok(echo));

    let scripted = ScriptedMid::new(|text| vec![text.to_uppercase()]);
    let answer = outputs(&scripted, vec![earlier(), question()]).unwrap();
    assert_eq!(answer.len(), 2);
    assert_eq!(
        answer[0],
        MidOutput::TextDelta {
            text: "HOW ARE YOU".into()
        }
    );
    assert_eq!(scripted.requests(), [earlier(), question()]);
}
