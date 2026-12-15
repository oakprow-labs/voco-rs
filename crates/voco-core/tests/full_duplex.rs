use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use voco_audio::PlaybackBuffer;
use voco_core::{
    AudioFrame, CancelTarget, CancelToken, Conversation, EchoMid, Event, HistoryEntry, Mid,
    MidInput, MidOutput, PlayedUpTo, ScriptedStt, ScriptedTts, Stt, SttEvent, TextKind, Tts,
    TtsInput, TurnAction, TurnId, TurnSignal,
};

const USER: &str = "how are you today";
const AGENT: &str = "echo: how are you today";
const CHUNK_ENDS: [u64; 5] = [96, 160, 224, 288, 368];
const DEVICE_BUFFER: usize = 32;

struct Outcome {
    history: Vec<HistoryEntry>,
    mid_input: Vec<MidInput>,
    actions: Vec<TurnAction>,
    played: u64,
}

fn collect<T: Send + 'static>(events: voco_core::EventStream<T>) -> Vec<Event<T>> {
    block_on(events.collect::<Vec<_>>())
        .into_iter()
        .map(Result::unwrap)
        .collect()
}

fn agent_reply(turn: TurnId, user: &str) -> String {
    let input = stream::iter([Event::new(
        turn,
        0,
        MidInput::UserText {
            kind: TextKind::Final,
            text: user.into(),
            speculative: false,
        },
    )])
    .boxed();
    collect(EchoMid::new().run(input, CancelToken::new()))
        .into_iter()
        .filter_map(|event| match event.kind {
            MidOutput::TextDelta { text } => Some(text),
            _ => None,
        })
        .collect()
}

fn play(playback: &PlaybackBuffer, frames: u64) {
    let mut out = [0.0; DEVICE_BUFFER];
    let mut left = frames as usize;
    while left > 0 {
        let n = left.min(DEVICE_BUFFER);
        if playback.render(&mut out[..n]) == 0 {
            return;
        }
        left -= n;
    }
}

fn interrupt_at(sample: u64) -> Outcome {
    let playback = PlaybackBuffer::new(16_000).unwrap();
    playback.push(&[0.0; 7]);
    play(&playback, 7);
    let mut conversation = Conversation::new();

    let step = conversation.handle(TurnSignal::SpeechStarted).unwrap();
    let [TurnAction::StartTurn(turn)] = step.actions[..] else {
        panic!("expected one StartTurn, got {:?}", step.actions);
    };
    let script = vec![
        SttEvent::SpeechStarted,
        SttEvent::Final {
            text: USER.into(),
            start_ms: 0,
            end_ms: 900,
        },
        SttEvent::SpeechStopped,
    ];
    let heard = collect(
        ScriptedStt::new(turn, script)
            .run(stream::empty::<AudioFrame>().boxed(), CancelToken::new()),
    );
    for event in heard {
        if let SttEvent::Final { text, .. } = event.kind {
            conversation.user_text(&text).unwrap();
        }
    }
    conversation.handle(TurnSignal::EndOfTurn).unwrap();

    let reply = agent_reply(turn, USER);
    assert_eq!(reply, AGENT);
    let mut tts_input: Vec<Event<TtsInput>> = Vec::new();
    for (seq, word) in reply.split_inclusive(' ').enumerate() {
        conversation.agent_text(word).unwrap();
        tts_input.push(Event::new(
            turn,
            seq as u64,
            TtsInput::Text { delta: word.into() },
        ));
    }
    tts_input.push(Event::new(turn, tts_input.len() as u64, TtsInput::Flush));

    let baseline = playback.played_frames();
    for event in
        collect(ScriptedTts::new().run(stream::iter(tts_input).boxed(), CancelToken::new()))
    {
        if conversation.agent_audio(&event).unwrap()
            && let voco_core::TtsOutput::Audio { frame, .. } = &event.kind
        {
            assert_eq!(playback.push(&frame.samples), frame.samples.len());
        }
    }

    play(&playback, sample);
    conversation.played_up_to(PlayedUpTo(playback.played_frames() - baseline));
    let mut actions = Vec::new();
    for action in conversation
        .handle(TurnSignal::SpeechStarted)
        .unwrap()
        .actions
    {
        if action == TurnAction::PausePlayback {
            playback.pause();
        }
        actions.push(action);
    }
    play(&playback, DEVICE_BUFFER as u64);
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    for action in &step.actions {
        if *action == TurnAction::FlushPlayback {
            playback.flush();
        }
    }
    actions.extend(step.actions);
    Outcome {
        history: conversation.history().entries().to_vec(),
        mid_input: step.mid_input,
        actions,
        played: playback.played_frames() - baseline,
    }
}

fn heard_at(sample: u64) -> String {
    match &interrupt_at(sample).mid_input[..] {
        [MidInput::Interrupted { heard_text }] => heard_text.clone(),
        other => panic!("expected one Interrupted, got {other:?}"),
    }
}

fn expected_history(heard: &str) -> Vec<HistoryEntry> {
    let mut history = vec![HistoryEntry::user(USER)];
    if !heard.is_empty() {
        history.push(HistoryEntry::interrupted_agent(heard));
    }
    history
}

fn check(sample: u64, heard: &str) {
    let outcome = interrupt_at(sample);
    assert_eq!(
        outcome.played,
        sample.min(*CHUNK_ENDS.last().unwrap()),
        "played frames at {sample}"
    );
    assert_eq!(
        outcome.mid_input,
        [MidInput::Interrupted {
            heard_text: heard.into()
        }],
        "heard text at {sample}"
    );
    assert_eq!(
        outcome.history,
        expected_history(heard),
        "history at {sample}"
    );
    assert_eq!(
        outcome.actions,
        [
            TurnAction::PausePlayback,
            TurnAction::Cancel(CancelTarget::Turn(TurnId(0))),
            TurnAction::FlushPlayback,
            TurnAction::StartTurn(TurnId(1)),
        ]
    );
}

#[test]
fn the_fake_tts_gives_the_expected_chunk_boundaries() {
    let mut end = 0;
    let ends: Vec<u64> = AGENT
        .split_inclusive(' ')
        .map(|word| {
            end += word.len() as u64 * 16;
            end
        })
        .collect();
    assert_eq!(ends, CHUNK_ENDS);
    assert_eq!(heard_at(CHUNK_ENDS[0]), "echo: ");
}

#[test]
fn interrupted_at_sample_zero_keeps_no_agent_text() {
    check(0, "");
}

#[test]
fn interrupted_one_sample_before_the_first_boundary_keeps_no_agent_text() {
    check(95, "");
}

#[test]
fn interrupted_at_the_first_boundary_keeps_the_first_chunk() {
    check(96, "echo: ");
}

#[test]
fn interrupted_one_sample_after_the_first_boundary_keeps_the_first_chunk() {
    check(97, "echo: ");
}

#[test]
fn interrupted_around_a_middle_boundary() {
    check(223, "echo: how ");
    check(224, "echo: how are ");
    check(225, "echo: how are ");
}

#[test]
fn interrupted_one_sample_before_the_end_drops_the_last_chunk() {
    check(367, "echo: how are you ");
}

#[test]
fn interrupted_at_the_last_sample_keeps_everything() {
    check(368, AGENT);
}

#[test]
fn interrupted_after_the_last_sample_keeps_everything() {
    check(369, AGENT);
    check(10_000, AGENT);
}

#[test]
fn audio_paused_by_the_barge_in_is_not_counted_as_heard() {
    let outcome = interrupt_at(100);
    assert_eq!(outcome.played, 100);
    assert_eq!(outcome.history, expected_history("echo: "));
}
