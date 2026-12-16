use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use voco_audio::PlaybackBuffer;
use voco_core::{
    CancelToken, Conversation, ConversationStep, EchoMid, Error, Event, HistoryEntry, Mid,
    MidInput, MidOutput, OverlapClass, OverlapCounts, OverlapInput, PlayedUpTo, ScriptedTts,
    TextKind, Tts, TtsInput, TtsOutput, TurnAction, TurnId, TurnSignal, TurnState,
};

const USER: &str = "how are you today";
const AGENT: &str = "echo: how are you today";
const CHUNK_ENDS: [u64; 5] = [96, 160, 224, 288, 368];
const DEVICE_BUFFER: usize = 32;

struct Call {
    conversation: Conversation,
    playback: PlaybackBuffer,
    baseline: u64,
    turn: TurnId,
}

fn collect<T: Send + 'static>(events: voco_core::EventStream<T>) -> Result<Vec<Event<T>>, Error> {
    block_on(events.collect::<Vec<_>>()).into_iter().collect()
}

fn backend(error: impl std::fmt::Debug) -> Error {
    Error::Backend(format!("{error:?}"))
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

impl Call {
    fn speaking() -> Result<Self, Error> {
        let playback = PlaybackBuffer::new(16_000).map_err(backend)?;
        playback.push(&[0.0; 5]);
        let mut call = Call {
            conversation: Conversation::new(),
            playback,
            baseline: 0,
            turn: TurnId(0),
        };
        call.render(5);
        let step = call.conversation.handle(TurnSignal::SpeechStarted)?;
        let [TurnAction::StartTurn(turn)] = step.actions[..] else {
            return Err(backend(step.actions));
        };
        call.turn = turn;
        call.conversation.user_text(USER)?;
        call.conversation.handle(TurnSignal::EndOfTurn)?;

        let reply = agent_reply(turn)?;
        let mut tts_input = Vec::new();
        for (seq, word) in reply.split_inclusive(' ').enumerate() {
            call.conversation.agent_text(word)?;
            tts_input.push(Event::new(
                turn,
                seq as u64,
                TtsInput::Text { delta: word.into() },
            ));
        }
        tts_input.push(Event::new(turn, tts_input.len() as u64, TtsInput::Flush));
        call.baseline = call.playback.played_frames();
        for event in
            collect(ScriptedTts::new().run(stream::iter(tts_input).boxed(), CancelToken::new()))?
        {
            if call.conversation.agent_audio(&event)?
                && let TtsOutput::Audio { frame, .. } = &event.kind
            {
                assert_eq!(call.playback.push(&frame.samples), frame.samples.len());
            }
        }
        Ok(call)
    }

    fn render(&self, frames: u64) {
        let mut out = [0.0; DEVICE_BUFFER];
        let mut left = frames as usize;
        while left > 0 {
            let n = left.min(DEVICE_BUFFER);
            if self.playback.render(&mut out[..n]) == 0 {
                return;
            }
            left -= n;
        }
    }

    fn played(&self) -> u64 {
        self.playback.played_frames() - self.baseline
    }

    fn play(&mut self, frames: u64) {
        self.render(frames);
        self.conversation
            .played_up_to(TurnId(0), PlayedUpTo(self.played()));
    }

    fn apply(&mut self, step: &ConversationStep) {
        for action in &step.actions {
            match action {
                TurnAction::PausePlayback => self.playback.pause(),
                TurnAction::ResumePlayback => self.playback.resume(),
                TurnAction::FlushPlayback => {
                    self.playback.flush();
                }
                _ => {}
            }
        }
    }

    fn speech_over_agent(&mut self) -> Result<(), Error> {
        let step = self.conversation.handle(TurnSignal::SpeechStarted)?;
        self.apply(&step);
        assert!(self.playback.is_paused());
        Ok(())
    }

    fn overlap(&mut self, script: &[(u64, OverlapInput)]) -> Result<Vec<ConversationStep>, Error> {
        let mut steps = Vec::new();
        for (at_ms, input) in script {
            self.render(DEVICE_BUFFER as u64);
            let step = self.conversation.overlap(*at_ms, input.clone())?;
            self.apply(&step);
            if step != ConversationStep::default() {
                steps.push(step);
            }
        }
        Ok(steps)
    }

    fn finish(&mut self) -> Result<(), Error> {
        self.play(10_000);
        assert_eq!(self.played(), CHUNK_ENDS[4]);
        self.conversation.handle(TurnSignal::AgentFinished)?;
        Ok(())
    }
}

fn words(text: &str) -> OverlapInput {
    OverlapInput::Transcript { text: text.into() }
}

fn resumed_without_interruption(
    paused_at: u64,
    script: &[(u64, OverlapInput)],
    class: OverlapClass,
) -> Result<(), Error> {
    let mut call = Call::speaking()?;
    call.play(paused_at);
    call.speech_over_agent()?;
    let steps = call.overlap(script)?;
    assert_eq!(call.played(), paused_at, "nothing plays while paused");
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0].actions, [TurnAction::ResumePlayback]);
    assert_eq!(steps[0].mid_input, []);
    assert_eq!(steps[0].overlap, Some(class));
    assert!(!call.playback.is_paused());
    assert_eq!(call.conversation.state(), TurnState::AgentSpeaking);
    assert_eq!(call.conversation.overlap_counts().interruption, 0);
    call.finish()?;
    assert_eq!(
        call.conversation.history().entries(),
        [HistoryEntry::user(USER), HistoryEntry::agent(AGENT)]
    );
    Ok(())
}

fn interrupted(paused_at: u64, script: &[(u64, OverlapInput)], heard: &str) -> Result<(), Error> {
    let mut call = Call::speaking()?;
    call.play(paused_at);
    call.speech_over_agent()?;
    let steps = call.overlap(script)?;
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(
        steps[0].actions,
        [
            TurnAction::Cancel(voco_core::CancelTarget::Turn(call.turn)),
            TurnAction::FlushPlayback,
            TurnAction::StartTurn(TurnId(call.turn.0 + 1)),
        ]
    );
    assert_eq!(
        steps[0].mid_input,
        [MidInput::Interrupted {
            heard_text: heard.into()
        }]
    );
    assert_eq!(steps[0].overlap, Some(OverlapClass::Interruption));
    assert_eq!(call.conversation.overlap_counts().interruption, 1);
    let mut expected = vec![HistoryEntry::user(USER)];
    if !heard.is_empty() {
        expected.push(HistoryEntry::interrupted_agent(heard));
    }
    assert_eq!(call.conversation.history().entries(), expected);
    call.playback.resume();
    call.render(10_000);
    assert_eq!(call.played(), paused_at, "the flushed audio never plays");
    Ok(())
}

#[test]
fn a_100_ms_cough_resumes_playback_and_logs_no_interruption() {
    resumed_without_interruption(
        130,
        &[(100, OverlapInput::SpeechStopped)],
        OverlapClass::Noise,
    )
    .unwrap();
}

#[test]
fn a_spoken_mm_hm_resumes_playback_and_logs_no_interruption() {
    resumed_without_interruption(
        130,
        &[(180, words("mm-hm")), (320, OverlapInput::SpeechStopped)],
        OverlapClass::Backchannel,
    )
    .unwrap();
}

#[test]
fn a_three_word_utterance_cancels_and_the_history_ends_at_the_heard_text() {
    interrupted(
        250,
        &[(150, words("wait")), (300, words("wait a second"))],
        "echo: how are ",
    )
    .unwrap();
}

#[test]
fn a_no_word_noise_after_confirmation_resumes() {
    resumed_without_interruption(
        130,
        &[
            (500, OverlapInput::Tick),
            (900, OverlapInput::SpeechStopped),
            (2_499, OverlapInput::Tick),
            (2_500, OverlapInput::Tick),
        ],
        OverlapClass::Noise,
    )
    .unwrap();
}

#[test]
fn a_no_word_noise_that_never_stops_resumes_at_the_timeout() {
    resumed_without_interruption(
        130,
        &[
            (500, OverlapInput::Tick),
            (2_499, OverlapInput::Tick),
            (2_500, OverlapInput::Tick),
        ],
        OverlapClass::Noise,
    )
    .unwrap();
}

#[test]
fn the_confirmed_noise_holds_the_pause_until_the_timeout() {
    let mut call = Call::speaking().unwrap();
    call.play(130);
    call.speech_over_agent().unwrap();
    let steps = call
        .overlap(&[
            (900, OverlapInput::SpeechStopped),
            (2_499, OverlapInput::Tick),
        ])
        .unwrap();
    assert_eq!(steps, []);
    assert!(call.playback.is_paused());
    assert_eq!(call.conversation.state(), TurnState::AgentPaused);
    assert_eq!(call.played(), 130);
}

#[test]
fn a_cough_paused_exactly_at_a_chunk_boundary_resumes_from_it() {
    resumed_without_interruption(
        CHUNK_ENDS[2],
        &[(100, OverlapInput::SpeechStopped)],
        OverlapClass::Noise,
    )
    .unwrap();
}

#[test]
fn an_interruption_after_a_resume_at_a_chunk_boundary_keeps_the_text_heard_on_both_sides() {
    let mut call = Call::speaking().unwrap();
    call.play(CHUNK_ENDS[2]);
    call.speech_over_agent().unwrap();
    call.overlap(&[(100, OverlapInput::SpeechStopped)]).unwrap();
    assert_eq!(call.conversation.heard_text(), "echo: how are ");
    call.play(CHUNK_ENDS[3] - CHUNK_ENDS[2] - 1);
    assert_eq!(call.played(), CHUNK_ENDS[3] - 1);
    assert_eq!(call.conversation.heard_text(), "echo: how are ");
    call.play(1);
    assert_eq!(call.conversation.heard_text(), "echo: how are you ");
    call.speech_over_agent().unwrap();
    let steps = call.overlap(&[(400, words("no no no"))]).unwrap();
    assert_eq!(
        steps[0].mid_input,
        [MidInput::Interrupted {
            heard_text: "echo: how are you ".into()
        }]
    );
    let mut counts = OverlapCounts::default();
    counts.noise = 1;
    counts.interruption = 1;
    assert_eq!(call.conversation.overlap_counts(), counts);
}

#[test]
fn a_three_word_utterance_at_a_chunk_boundary_keeps_that_chunk() {
    interrupted(
        CHUNK_ENDS[2],
        &[(300, words("wait a second"))],
        "echo: how are ",
    )
    .unwrap();
}

#[test]
fn a_three_word_utterance_one_sample_before_a_chunk_boundary_drops_that_chunk() {
    interrupted(
        CHUNK_ENDS[2] - 1,
        &[(300, words("wait a second"))],
        "echo: how ",
    )
    .unwrap();
}
