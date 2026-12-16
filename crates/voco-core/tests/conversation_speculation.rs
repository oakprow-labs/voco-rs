use std::time::Duration;

use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use voco_core::{
    CancelTarget, CancelToken, Conversation, ConversationStep, EchoMid, Error, Event, EventBus,
    EventStream, HistoryEntry, Mid, MidInput, MidOutput, OverlapClass, OverlapInput, PlayedUpTo,
    ScriptedMid, ScriptedTts, SpecId, SpeculationConfig, SpeculationStats, SttEvent, TextKind, Tts,
    TtsInput, TtsOutput, TurnAction, TurnId, TurnSignal, TurnState,
};

const QUESTION: &str = "what time is it";
const CHANGED: &str = "what time is it in Paris";

fn reply(text: &str) -> Vec<String> {
    vec!["You said ".into(), text.into(), ".".into()]
}

fn spoken(text: &str) -> String {
    reply(text).concat()
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn config() -> SpeculationConfig {
    SpeculationConfig::default().enabled(true)
}

fn partial(text: &str) -> SttEvent {
    SttEvent::Partial {
        text: text.into(),
        stable_prefix_len: text.len(),
    }
}

fn paused_question() -> Vec<(u64, SttEvent)> {
    vec![
        (0, SttEvent::SpeechStarted),
        (300, partial(QUESTION)),
        (600, SttEvent::SpeechStopped),
    ]
}

struct Live {
    id: SpecId,
    token: CancelToken,
    output: EventStream<MidOutput>,
}

struct Driver {
    conversation: Conversation,
    mid: ScriptedMid,
    bus: EventBus,
    live: Option<Live>,
    tts_input: Vec<TtsInput>,
    tts_before_end_of_turn: usize,
    steps: Vec<ConversationStep>,
}

impl Driver {
    fn new(conversation: Conversation) -> Self {
        Self {
            conversation,
            mid: ScriptedMid::new(reply),
            bus: EventBus::new(),
            live: None,
            tts_input: Vec::new(),
            tts_before_end_of_turn: 0,
            steps: Vec::new(),
        }
    }

    fn speculating() -> Self {
        let mid = ScriptedMid::new(reply);
        let conversation = Conversation::new().with_speculation(config(), &mid.capabilities());
        Self {
            mid,
            ..Self::new(conversation)
        }
    }

    fn turn(&self) -> TurnId {
        self.conversation.current_turn().unwrap_or(TurnId(0))
    }

    fn request(&mut self, input: MidInput, token: CancelToken) -> EventStream<MidOutput> {
        let event = self.bus.emit(self.turn(), input);
        self.mid.run(stream::iter([event]).boxed(), token)
    }

    fn apply(&mut self, step: ConversationStep) -> Result<(), Error> {
        for action in &step.actions {
            if let TurnAction::Cancel(CancelTarget::Spec(id)) = action {
                let live = self
                    .live
                    .take()
                    .ok_or_else(|| Error::Backend(format!("cancel of {id:?} with nothing live")))?;
                assert_eq!(live.id, *id);
                live.token.cancel();
                let late = block_on(live.output.collect::<Vec<_>>());
                assert!(late.is_empty(), "a cancelled speculation produced {late:?}");
            }
        }
        if let Some((id, input)) = step.speculation.clone() {
            assert!(
                step.actions.contains(&TurnAction::StartSpeculation(id)),
                "{step:?}"
            );
            let token = CancelToken::new();
            let output = self.request(input, token.clone());
            self.live = Some(Live { id, token, output });
        }
        self.tts_input.extend(step.tts_input.iter().cloned());
        for input in &step.mid_input {
            if let MidInput::UserText {
                kind: TextKind::Final,
                ..
            } = input
            {
                let mut output = self.request(input.clone(), CancelToken::new());
                while let Some(event) = block_on(output.next()) {
                    match event?.kind {
                        MidOutput::TextDelta { text } => {
                            self.conversation.agent_text(&text)?;
                            self.tts_input.push(TtsInput::Text { delta: text });
                        }
                        MidOutput::Done { .. } => self.tts_input.push(TtsInput::Flush),
                        _ => {}
                    }
                }
            }
        }
        self.steps.push(step);
        Ok(())
    }

    fn hear(&mut self, script: &[(u64, SttEvent)]) -> Result<(), Error> {
        for (at, event) in script {
            let step = self.conversation.stt_event(ms(*at), event)?;
            self.apply(step)?;
        }
        Ok(())
    }

    fn tick(&mut self, at: u64) -> Result<(), Error> {
        let step = self.conversation.tick(ms(at))?;
        self.apply(step)
    }

    fn pull(&mut self, events: usize) -> Result<(), Error> {
        for _ in 0..events {
            let Some(live) = self.live.as_mut() else {
                return Ok(());
            };
            let id = live.id;
            let Some(event) = block_on(live.output.next()) else {
                return Ok(());
            };
            let tts = self.conversation.speculation_output(id, &event?.kind)?;
            self.tts_input.extend(tts);
        }
        Ok(())
    }

    fn end_of_turn(&mut self, at: u64, final_text: &str) -> Result<ConversationStep, Error> {
        self.tts_before_end_of_turn = self.tts_input.len();
        let step = self.conversation.end_of_turn(ms(at), final_text)?;
        self.apply(step.clone())?;
        Ok(step)
    }

    fn spoken_text(&self) -> String {
        self.tts_input
            .iter()
            .filter_map(|input| match input {
                TtsInput::Text { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect()
    }

    fn audio(&self) -> Result<Vec<Event<TtsOutput>>, Error> {
        let events: Vec<_> = self
            .tts_input
            .iter()
            .cloned()
            .zip(0..)
            .map(|(kind, seq)| Event::new(self.turn(), seq, kind))
            .collect();
        block_on(
            ScriptedTts::new()
                .run(stream::iter(events).boxed(), CancelToken::new())
                .collect::<Vec<_>>(),
        )
        .into_iter()
        .collect()
    }

    fn audio_samples(&self) -> Result<usize, Error> {
        Ok(self
            .audio()?
            .into_iter()
            .map(|event| match event.kind {
                TtsOutput::Audio { frame, .. } => frame.samples.len(),
                _ => 0,
            })
            .sum())
    }

    fn user_texts(&self) -> Vec<(TextKind, String, bool)> {
        self.mid
            .requests()
            .into_iter()
            .filter_map(|input| match input {
                MidInput::UserText {
                    kind,
                    text,
                    speculative,
                } => Some((kind, text, speculative)),
                _ => None,
            })
            .collect()
    }

    fn stats(&self) -> SpeculationStats {
        self.conversation.speculation_stats()
    }
}

fn one_turn(mut driver: Driver, pulled: usize, final_text: &str) -> Result<Driver, Error> {
    driver.hear(&paused_question())?;
    driver.tick(800)?;
    driver.pull(pulled)?;
    driver.end_of_turn(1_000, final_text)?;
    driver.pull(usize::MAX)?;
    Ok(driver)
}

#[test]
fn speculation_is_off_by_default() -> Result<(), Error> {
    let mid = ScriptedMid::new(reply);
    let configured =
        Conversation::new().with_speculation(SpeculationConfig::default(), &mid.capabilities());
    for conversation in [Conversation::new(), configured] {
        let driver = one_turn(Driver::new(conversation), 4, QUESTION)?;
        assert!(driver.steps.iter().all(|step| step.speculation.is_none()));
        assert_eq!(
            driver.user_texts(),
            vec![(TextKind::Final, QUESTION.to_owned(), false)]
        );
        assert_eq!(driver.spoken_text(), spoken(QUESTION));
        assert_eq!(driver.stats(), SpeculationStats::default());
    }
    Ok(())
}

#[test]
fn a_mid_that_cannot_speculate_never_speculates() -> Result<(), Error> {
    let conversation =
        Conversation::new().with_speculation(config(), &EchoMid::new().capabilities());
    let driver = one_turn(Driver::new(conversation), 4, QUESTION)?;
    assert!(driver.steps.iter().all(|step| step.speculation.is_none()));
    assert_eq!(driver.stats(), SpeculationStats::default());
    Ok(())
}

#[test]
fn speculation_on_and_off_give_the_same_audio_for_a_matching_final() -> Result<(), Error> {
    let off = one_turn(Driver::new(Conversation::new()), 0, QUESTION)?;
    for pulled in 0..=4 {
        let on = one_turn(Driver::speculating(), pulled, QUESTION)?;
        assert_eq!(on.spoken_text(), off.spoken_text(), "after {pulled} events");
        assert_eq!(on.tts_input, off.tts_input, "after {pulled} events");
        assert_eq!(on.audio()?, off.audio()?);
        assert_eq!(on.audio_samples()?, spoken(QUESTION).len() * 16);
        assert_eq!(on.tts_before_end_of_turn, 0);
        assert_eq!(
            on.user_texts(),
            vec![(TextKind::Partial, QUESTION.to_owned(), true)],
            "no regeneration after {pulled} events"
        );
        let stats = on.stats();
        assert_eq!((stats.started, stats.hits, stats.discards), (1, 1, 0));
        assert_eq!(stats.saved, ms(200));
        assert_eq!(on.conversation.state(), TurnState::AgentSpeaking);
    }
    Ok(())
}

#[test]
fn the_speculation_starts_when_the_silence_reaches_the_minimum() -> Result<(), Error> {
    let mut driver = Driver::speculating();
    driver.hear(&paused_question())?;
    assert_eq!(driver.conversation.state(), TurnState::UserSpeaking);
    driver.tick(799)?;
    assert!(driver.live.is_none());
    driver.tick(800)?;
    let started = driver
        .steps
        .last()
        .and_then(|step| step.speculation.clone());
    assert_eq!(
        started,
        Some((
            SpecId(0),
            MidInput::UserText {
                kind: TextKind::Partial,
                text: QUESTION.to_owned(),
                speculative: true,
            }
        ))
    );
    assert_eq!(driver.conversation.state(), TurnState::Speculating);
    Ok(())
}

#[test]
fn a_promoted_speculation_is_recorded_as_heard_agent_text() -> Result<(), Error> {
    let mut driver = one_turn(Driver::speculating(), 4, QUESTION)?;
    driver.conversation.handle(TurnSignal::AgentFinished)?;
    assert_eq!(
        driver.conversation.history().entries(),
        [
            HistoryEntry::user(QUESTION),
            HistoryEntry::agent(spoken(QUESTION)),
        ]
    );
    Ok(())
}

#[test]
fn a_changed_final_restarts_and_only_the_restarted_audio_is_heard() -> Result<(), Error> {
    let wasted = [0, 1, 2, 3, 3];
    for (pulled, wasted) in (0..=4).zip(wasted) {
        let mut driver = Driver::speculating();
        driver.hear(&paused_question())?;
        driver.tick(800)?;
        driver.pull(pulled)?;
        let step = driver.end_of_turn(1_000, CHANGED)?;
        assert!(
            step.actions
                .contains(&TurnAction::Cancel(CancelTarget::Spec(SpecId(0))))
        );
        assert_eq!(step.promoted, None);
        assert!(step.tts_input.is_empty());
        assert_eq!(
            step.mid_input,
            vec![MidInput::UserText {
                kind: TextKind::Final,
                text: CHANGED.to_owned(),
                speculative: false,
            }]
        );
        assert_eq!(driver.tts_before_end_of_turn, 0);
        assert_eq!(
            driver.spoken_text(),
            spoken(CHANGED),
            "after {pulled} events"
        );
        assert_eq!(driver.audio_samples()?, spoken(CHANGED).len() * 16);
        let late = MidOutput::TextDelta {
            text: "stale".into(),
        };
        assert!(
            driver
                .conversation
                .speculation_output(SpecId(0), &late)?
                .is_empty()
        );
        let stats = driver.stats();
        assert_eq!((stats.hits, stats.discards), (0, 1));
        assert_eq!(stats.wasted_tokens, wasted, "after {pulled} events");
    }
    Ok(())
}

#[test]
fn resumed_speech_discards_the_speculation_in_flight() -> Result<(), Error> {
    let mut driver = Driver::speculating();
    driver.hear(&paused_question())?;
    driver.tick(800)?;
    driver.pull(2)?;
    let step = driver
        .conversation
        .stt_event(ms(900), &SttEvent::SpeechStarted)?;
    assert_eq!(
        step.actions,
        vec![TurnAction::Cancel(CancelTarget::Spec(SpecId(0)))]
    );
    driver.apply(step)?;
    assert_eq!(driver.conversation.state(), TurnState::UserSpeaking);
    assert!(driver.tts_input.is_empty());
    let stats = driver.stats();
    assert_eq!((stats.discards, stats.wasted_tokens), (1, 2));

    driver.hear(&[(1_200, partial(CHANGED)), (1_300, SttEvent::SpeechStopped)])?;
    driver.tick(1_500)?;
    driver.end_of_turn(1_600, CHANGED)?;
    driver.pull(usize::MAX)?;
    assert_eq!(driver.spoken_text(), spoken(CHANGED));
    let stats = driver.stats();
    assert_eq!((stats.started, stats.retries, stats.hits), (2, 1, 1));
    Ok(())
}

#[test]
fn a_barge_in_during_a_promoted_speculative_stream_discards_the_rest() -> Result<(), Error> {
    let mut driver = Driver::speculating();
    driver.hear(&paused_question())?;
    driver.tick(800)?;
    driver.pull(1)?;
    let step = driver.end_of_turn(1_000, QUESTION)?;
    assert_eq!(step.promoted, Some(SpecId(0)));
    assert_eq!(
        step.tts_input,
        vec![TtsInput::Text {
            delta: "You said ".into()
        }]
    );
    for event in driver.audio()? {
        driver.conversation.agent_audio(&event)?;
    }
    driver
        .conversation
        .played_up_to(TurnId(0), PlayedUpTo(("You said ".len() * 16) as u64));

    let pause = driver.conversation.handle(TurnSignal::SpeechStarted)?;
    assert_eq!(pause.actions, vec![TurnAction::PausePlayback]);
    let step = driver.conversation.overlap(
        0,
        OverlapInput::Transcript {
            text: "no stop that".into(),
        },
    )?;
    assert_eq!(step.overlap, Some(OverlapClass::Interruption));
    assert!(
        step.actions
            .contains(&TurnAction::Cancel(CancelTarget::Turn(TurnId(0))))
    );
    assert!(
        step.actions
            .contains(&TurnAction::Cancel(CancelTarget::Spec(SpecId(0))))
    );
    driver.apply(step)?;
    assert!(driver.live.is_none());

    let before = driver.tts_input.len();
    for late in [
        MidOutput::TextDelta {
            text: QUESTION.into(),
        },
        MidOutput::TextDelta { text: ".".into() },
    ] {
        assert!(
            driver
                .conversation
                .speculation_output(SpecId(0), &late)?
                .is_empty()
        );
    }
    assert_eq!(driver.tts_input.len(), before);
    assert_eq!(
        driver.conversation.history().entries().last(),
        Some(&HistoryEntry::interrupted_agent("You said "))
    );
    assert_eq!(driver.conversation.state(), TurnState::UserSpeaking);
    Ok(())
}

#[test]
fn an_interruption_without_a_promoted_stream_cancels_no_speculation() -> Result<(), Error> {
    let mut driver = one_turn(Driver::speculating(), 4, QUESTION)?;
    driver.conversation.handle(TurnSignal::SpeechStarted)?;
    let step = driver
        .conversation
        .handle(TurnSignal::InterruptionConfirmed)?;
    assert!(
        !step
            .actions
            .iter()
            .any(|action| matches!(action, TurnAction::Cancel(CancelTarget::Spec(_))))
    );
    Ok(())
}

fn pause_and_resume(driver: &mut Driver, cycles: u64) -> Result<(), Error> {
    driver.hear(&[(0, SttEvent::SpeechStarted)])?;
    for cycle in 0..cycles {
        let base = 1_000 * cycle;
        let text = format!("{QUESTION} {}", "and ".repeat(cycle as usize + 1));
        driver.hear(&[
            (base + 100, partial(&text)),
            (base + 200, SttEvent::SpeechStopped),
        ])?;
        driver.tick(base + 400)?;
        driver.hear(&[(base + 500, SttEvent::SpeechStarted)])?;
    }
    Ok(())
}

#[test]
fn max_retries_caps_the_speculations_of_a_turn() -> Result<(), Error> {
    for (cycles, started) in [(1, 1), (2, 2), (3, 2)] {
        let mid = ScriptedMid::new(reply);
        let conversation =
            Conversation::new().with_speculation(config().max_retries(2), &mid.capabilities());
        let mut driver = Driver {
            mid,
            ..Driver::new(conversation)
        };
        pause_and_resume(&mut driver, cycles)?;
        let stats = driver.stats();
        assert_eq!(stats.started, started, "{cycles} pauses");
        assert_eq!(stats.retries, started - 1, "{cycles} pauses");
        assert_eq!(stats.discards, started, "{cycles} pauses");
        assert_eq!(driver.conversation.state(), TurnState::UserSpeaking);
    }
    Ok(())
}

#[test]
fn stt_events_outside_a_user_turn_change_nothing() -> Result<(), Error> {
    let mut driver = one_turn(Driver::speculating(), 4, QUESTION)?;
    for event in [
        SttEvent::SpeechStopped,
        partial(CHANGED),
        SttEvent::EndOfTurnHint { p: 1.0 },
    ] {
        let step = driver.conversation.stt_event(ms(2_000), &event)?;
        assert_eq!(step, ConversationStep::default());
    }
    assert_eq!(driver.conversation.state(), TurnState::AgentSpeaking);
    let tick = driver.conversation.tick(ms(3_000))?;
    assert_eq!(tick, ConversationStep::default());

    let mut idle = Driver::speculating();
    let step = idle.conversation.stt_event(ms(0), &partial(QUESTION))?;
    assert_eq!(step, ConversationStep::default());
    assert_eq!(idle.conversation.state(), TurnState::Listening);
    assert!(matches!(
        idle.conversation.end_of_turn(ms(0), QUESTION),
        Err(Error::InvalidTransition(_))
    ));
    Ok(())
}

#[test]
fn speech_start_while_listening_starts_a_turn() -> Result<(), Error> {
    let mut driver = Driver::speculating();
    let step = driver
        .conversation
        .stt_event(ms(0), &SttEvent::SpeechStarted)?;
    assert_eq!(step.actions, vec![TurnAction::StartTurn(TurnId(0))]);
    assert_eq!(driver.conversation.state(), TurnState::UserSpeaking);
    Ok(())
}
