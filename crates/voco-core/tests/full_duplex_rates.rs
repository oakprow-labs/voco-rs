use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use voco_audio::PlaybackBuffer;
use voco_core::{
    CancelToken, Conversation, EchoMid, Error, Event, HistoryEntry, Mid, MidInput, MidOutput,
    PlayedUpTo, ScriptedTts, TextKind, Tts, TtsInput, TtsOutput, TurnAction, TurnId, TurnSignal,
};

const USER: &str = "how are you today";
const AGENT: &str = "echo: how are you today";
const DEVICE_BUFFER: usize = 32;

#[derive(Debug)]
struct Outcome {
    history: Vec<HistoryEntry>,
    mid_input: Vec<MidInput>,
}

fn collect<T: Send + 'static>(events: voco_core::EventStream<T>) -> Result<Vec<Event<T>>, Error> {
    block_on(events.collect::<Vec<_>>()).into_iter().collect()
}

fn agent_reply(turn: TurnId) -> Result<String, Error> {
    let input = stream::iter([Event::new(
        turn,
        0,
        MidInput::UserText {
            kind: TextKind::Final,
            text: USER.into(),
            speculative: false,
        },
    )])
    .boxed();
    Ok(collect(EchoMid::new().run(input, CancelToken::new()))?
        .into_iter()
        .filter_map(|event| match event.kind {
            MidOutput::TextDelta { text } => Some(text),
            _ => None,
        })
        .collect())
}

fn to_device_rate(samples: &[f32], tts_rate: u32, device_rate: u32) -> Vec<f32> {
    if device_rate >= tts_rate {
        let repeat = (device_rate / tts_rate) as usize;
        samples
            .iter()
            .flat_map(|&sample| std::iter::repeat_n(sample, repeat))
            .collect()
    } else {
        let step = (tts_rate / device_rate) as usize;
        samples.iter().step_by(step).copied().collect()
    }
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

fn interrupt_at(device_rate: u32, device_sample: u64) -> Result<Outcome, Error> {
    let playback =
        PlaybackBuffer::new(48_000).map_err(|error| Error::Backend(format!("{error:?}")))?;
    playback.push(&[0.0; 7]);
    play(&playback, 7);
    let mut conversation = Conversation::new();

    let step = conversation.handle(TurnSignal::SpeechStarted)?;
    let [TurnAction::StartTurn(turn)] = step.actions[..] else {
        return Err(Error::Backend(format!(
            "expected one StartTurn, got {:?}",
            step.actions
        )));
    };
    conversation.user_text(USER)?;
    conversation.handle(TurnSignal::EndOfTurn)?;

    let reply = agent_reply(turn)?;
    let mut tts_input: Vec<Event<TtsInput>> = Vec::new();
    for (seq, word) in reply.split_inclusive(' ').enumerate() {
        conversation.agent_text(word)?;
        tts_input.push(Event::new(
            turn,
            seq as u64,
            TtsInput::Text { delta: word.into() },
        ));
    }
    tts_input.push(Event::new(turn, tts_input.len() as u64, TtsInput::Flush));

    let baseline = playback.played_frames();
    let mut tts_rate = None;
    for event in
        collect(ScriptedTts::new().run(stream::iter(tts_input).boxed(), CancelToken::new()))?
    {
        if conversation.agent_audio(&event)?
            && let TtsOutput::Audio { frame, .. } = &event.kind
        {
            tts_rate = Some(frame.sample_rate);
            let device = to_device_rate(&frame.samples, frame.sample_rate, device_rate);
            assert_eq!(playback.push(&device), device.len());
        }
    }
    let tts_rate = tts_rate.ok_or_else(|| Error::Backend("no TTS audio".into()))?;

    play(&playback, device_sample);
    conversation.played_up_to(
        TurnId(0),
        PlayedUpTo::from_device_frames(playback.played_frames() - baseline, device_rate, tts_rate)?,
    );
    for action in conversation.handle(TurnSignal::SpeechStarted)?.actions {
        if action == TurnAction::PausePlayback {
            playback.pause();
        }
    }
    let step = conversation.handle(TurnSignal::InterruptionConfirmed)?;
    if step.actions.contains(&TurnAction::FlushPlayback) {
        playback.flush();
    }
    Ok(Outcome {
        history: conversation.history().entries().to_vec(),
        mid_input: step.mid_input,
    })
}

fn check(device_rate: u32, device_sample: u64, heard: &str) {
    let outcome = interrupt_at(device_rate, device_sample);
    assert!(
        outcome.is_ok(),
        "interrupt at {device_sample} of {device_rate}: {outcome:?}"
    );
    let Ok(outcome) = outcome else { return };
    assert_eq!(
        outcome.mid_input,
        [MidInput::Interrupted {
            heard_text: heard.into()
        }],
        "heard text at {device_sample} of {device_rate}"
    );
    let mut expected = vec![HistoryEntry::user(USER)];
    if !heard.is_empty() {
        expected.push(HistoryEntry::interrupted_agent(heard));
    }
    assert_eq!(
        outcome.history, expected,
        "history at {device_sample} of {device_rate}"
    );
}

#[test]
fn a_device_faster_than_the_tts_keeps_exactly_the_played_text() {
    check(48_000, 0, "");
    check(48_000, 287, "");
    check(48_000, 288, "echo: ");
    check(48_000, 289, "echo: ");
    check(48_000, 671, "echo: how ");
    check(48_000, 672, "echo: how are ");
    check(48_000, 1_103, "echo: how are you ");
    check(48_000, 1_104, AGENT);
}

#[test]
fn a_device_slower_than_the_tts_keeps_exactly_the_played_text() {
    check(8_000, 47, "");
    check(8_000, 48, "echo: ");
    check(8_000, 111, "echo: how ");
    check(8_000, 112, "echo: how are ");
    check(8_000, 183, "echo: how are you ");
    check(8_000, 184, AGENT);
}
