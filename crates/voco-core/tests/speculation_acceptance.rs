use std::time::Duration;

use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use proptest::prelude::*;
use voco_core::{
    CancelTarget, CancelToken, Error, Event, EventBus, EventStream, Mid, MidInput, MidOutput,
    ScriptedMid, ScriptedStt, ScriptedTts, SpecId, SpeculationAction, SpeculationConfig,
    SpeculationOutcome, SpeculationStats, Speculator, Stt, SttEvent, TextKind, Tts, TtsInput,
    TtsOutput, TurnAction, TurnId, TurnManager, TurnSignal, TurnState,
};

const QUESTION: &str = "what time is it";
const CHANGED: &str = "what time is it in Paris";
const REPLY_EVENTS: usize = 4;

fn reply(text: &str) -> Vec<String> {
    vec!["You said ".into(), text.into(), ".".into()]
}

fn spoken(text: &str) -> String {
    reply(text).concat()
}

fn config() -> SpeculationConfig {
    SpeculationConfig::default()
        .enabled(true)
        .min_stable_words(2)
        .min_silence(Duration::from_millis(200))
        .max_speech_duration(Duration::from_secs(10))
        .max_retries(3)
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn partial(text: &str) -> SttEvent {
    SttEvent::Partial {
        text: text.into(),
        stable_prefix_len: text.len(),
    }
}

fn final_event(text: &str) -> SttEvent {
    SttEvent::Final {
        text: text.into(),
        start_ms: 0,
        end_ms: 1_000,
    }
}

fn quiet() -> SttEvent {
    SttEvent::EndOfTurnHint { p: 0.1 }
}

#[derive(Debug, Default)]
struct Run {
    tts_input: Vec<TtsInput>,
    tts_before_end_of_turn: usize,
    audio_before_end_of_turn: usize,
    audio_samples: usize,
    mid_requests: Vec<MidInput>,
    stats: SpeculationStats,
    states: Vec<TurnState>,
}

impl Run {
    fn spoken_text(&self) -> String {
        self.tts_input
            .iter()
            .filter_map(|input| match input {
                TtsInput::Text { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect()
    }

    fn user_texts(&self) -> Vec<(TextKind, String, bool)> {
        self.mid_requests
            .iter()
            .filter_map(|input| match input {
                MidInput::UserText {
                    kind,
                    text,
                    speculative,
                } => Some((*kind, text.clone(), *speculative)),
                _ => None,
            })
            .collect()
    }
}

struct Speculation {
    id: SpecId,
    token: CancelToken,
    output: EventStream<MidOutput>,
}

struct Pipeline {
    manager: TurnManager,
    speculator: Speculator,
    mid: ScriptedMid,
    mid_bus: EventBus,
    turn: TurnId,
    live: Option<Speculation>,
    run: Run,
}

fn audio_samples(tts_input: &[TtsInput], turn: TurnId) -> Result<usize, Error> {
    let events: Vec<_> = tts_input
        .iter()
        .cloned()
        .zip(0..)
        .map(|(kind, seq)| Event::new(turn, seq, kind))
        .collect();
    let out = block_on(
        ScriptedTts::new()
            .run(stream::iter(events).boxed(), CancelToken::new())
            .collect::<Vec<_>>(),
    );
    let mut samples = 0;
    for event in out {
        if let TtsOutput::Audio { frame, .. } = event?.kind {
            samples += frame.samples.len();
        }
    }
    Ok(samples)
}

fn stop(live: Speculation) {
    live.token.cancel();
    let late = block_on(live.output.collect::<Vec<_>>());
    assert!(late.is_empty(), "a cancelled speculation produced {late:?}");
}

impl Pipeline {
    fn new(config: SpeculationConfig) -> Self {
        let mid = ScriptedMid::new(reply);
        let speculator = Speculator::new(config, &mid.capabilities());
        Self {
            manager: TurnManager::new(),
            speculator,
            mid,
            mid_bus: EventBus::new(),
            turn: TurnId(0),
            live: None,
            run: Run::default(),
        }
    }

    fn signal(&mut self, signal: TurnSignal) -> Result<Vec<TurnAction>, Error> {
        let actions = self.manager.handle(signal)?;
        self.run.states.push(self.manager.state());
        Ok(actions)
    }

    fn request(&mut self, input: MidInput, token: CancelToken) -> EventStream<MidOutput> {
        let event = self.mid_bus.emit(self.turn, input);
        self.mid.run(stream::iter([event]).boxed(), token)
    }

    fn act(&mut self, at: Duration, actions: Vec<SpeculationAction>) -> Result<(), Error> {
        for action in actions {
            match action {
                SpeculationAction::Discard(id) => {
                    let actions = self.signal(TurnSignal::SpeechStarted)?;
                    assert_eq!(actions, vec![TurnAction::Cancel(CancelTarget::Spec(id))]);
                    let Some(live) = self.live.take() else {
                        return Err(Error::Backend("discard without a speculation".into()));
                    };
                    assert_eq!(live.id, id);
                    stop(live);
                }
                SpeculationAction::Start { .. } => {
                    let actions = self.signal(TurnSignal::StablePartial)?;
                    let [TurnAction::StartSpeculation(id)] = actions[..] else {
                        return Err(Error::Backend(format!("unexpected {actions:?}")));
                    };
                    let input = self.speculator.start(at, id)?;
                    let token = CancelToken::new();
                    let output = self.request(input, token.clone());
                    self.live = Some(Speculation { id, token, output });
                }
                other => return Err(Error::Backend(format!("unknown action {other:?}"))),
            }
        }
        Ok(())
    }

    fn hear(&mut self, script: &[(u64, SttEvent)]) -> Result<(), Error> {
        let events: Vec<SttEvent> = script.iter().map(|(_, event)| event.clone()).collect();
        let heard = block_on(
            ScriptedStt::new(self.turn, events)
                .run(stream::empty().boxed(), CancelToken::new())
                .collect::<Vec<_>>(),
        );
        for ((at, _), event) in script.iter().zip(heard) {
            let event = event?.kind;
            let at = ms(*at);
            if event == SttEvent::SpeechStarted && self.manager.state() == TurnState::Listening {
                let actions = self.signal(TurnSignal::SpeechStarted)?;
                if let [TurnAction::StartTurn(turn)] = actions[..] {
                    self.turn = turn;
                }
            }
            let mut actions = self.speculator.observe(at, &event);
            actions.extend(self.speculator.tick(at));
            self.act(at, actions)?;
        }
        Ok(())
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
            let tts = self.speculator.mid_output(id, &event?.kind)?;
            self.run.tts_input.extend(tts);
        }
        Ok(())
    }

    fn end_of_turn(mut self, at: u64, final_text: &str) -> Result<Run, Error> {
        self.run.tts_before_end_of_turn = self.run.tts_input.len();
        self.run.audio_before_end_of_turn = audio_samples(&self.run.tts_input, self.turn)?;
        self.signal(TurnSignal::EndOfTurn)?;
        match self.speculator.end_of_turn(ms(at), final_text)? {
            SpeculationOutcome::Promote { spec_id, tts } => {
                assert_eq!(self.live.as_ref().map(|live| live.id), Some(spec_id));
                self.run.tts_input.extend(tts);
                self.pull(usize::MAX)?;
            }
            SpeculationOutcome::Restart { cancel, input } => {
                if let Some(live) = self.live.take() {
                    assert_eq!(cancel, Some(live.id));
                    let cancel = MidInput::Cancel(CancelTarget::Spec(live.id));
                    stop(live);
                    let sent = self.request(cancel, CancelToken::new());
                    assert!(block_on(sent.collect::<Vec<_>>()).is_empty());
                }
                let mut output = self.request(input, CancelToken::new());
                while let Some(event) = block_on(output.next()) {
                    match event?.kind {
                        MidOutput::TextDelta { text } => {
                            self.run.tts_input.push(TtsInput::Text { delta: text });
                        }
                        MidOutput::Done { .. } => self.run.tts_input.push(TtsInput::Flush),
                        _ => {}
                    }
                }
            }
            other => return Err(Error::Backend(format!("unknown outcome {other:?}"))),
        }
        self.run.audio_samples = audio_samples(&self.run.tts_input, self.turn)?;
        self.run.mid_requests = self.mid.requests();
        self.run.stats = self.speculator.stats();
        Ok(self.run)
    }
}

fn paused_question() -> Vec<(u64, SttEvent)> {
    vec![
        (0, SttEvent::SpeechStarted),
        (300, partial(QUESTION)),
        (600, SttEvent::SpeechStopped),
        (800, quiet()),
    ]
}

fn turn(
    script: &[(u64, SttEvent)],
    pulled_before_final: usize,
    final_at: u64,
    final_text: &str,
) -> Result<Run, Error> {
    let mut pipeline = Pipeline::new(config());
    pipeline.hear(script)?;
    pipeline.pull(pulled_before_final)?;
    pipeline.hear(&[(final_at, final_event(final_text))])?;
    pipeline.end_of_turn(final_at, final_text)
}

#[test]
fn a_matching_final_promotes_with_zero_regeneration() -> Result<(), Error> {
    for pulled in 0..=REPLY_EVENTS {
        let run = turn(&paused_question(), pulled, 1_000, QUESTION)?;
        assert_eq!(
            run.user_texts(),
            vec![(TextKind::Partial, QUESTION.to_owned(), true)],
            "one request, the speculation, after {pulled} events"
        );
        assert_eq!(run.spoken_text(), spoken(QUESTION));
        assert_eq!(run.tts_input.last(), Some(&TtsInput::Flush));
        assert_eq!(run.audio_samples, spoken(QUESTION).len() * 16);
        assert_eq!(run.stats.started, 1);
        assert_eq!(run.stats.hits, 1);
        assert_eq!(run.stats.discards, 0);
        assert_eq!(run.stats.wasted_tokens, 0);
        assert_eq!(run.stats.saved, ms(200));
        assert_eq!(
            run.states,
            vec![
                TurnState::UserSpeaking,
                TurnState::Speculating,
                TurnState::AgentSpeaking
            ]
        );
    }
    Ok(())
}

#[test]
fn a_matching_final_with_punctuation_and_case_promotes() -> Result<(), Error> {
    let run = turn(&paused_question(), 2, 1_000, "What time is it?")?;
    assert_eq!(run.user_texts().len(), 1);
    assert_eq!(run.spoken_text(), spoken(QUESTION));
    assert_eq!(run.stats.hits, 1);
    Ok(())
}

#[test]
fn a_changed_final_cancels_and_restarts() -> Result<(), Error> {
    let wasted = [0, 1, 2, 3, 3];
    for (pulled, wasted) in (0..=REPLY_EVENTS).zip(wasted) {
        let run = turn(&paused_question(), pulled, 1_000, CHANGED)?;
        assert_eq!(
            run.user_texts(),
            vec![
                (TextKind::Partial, QUESTION.to_owned(), true),
                (TextKind::Final, CHANGED.to_owned(), false),
            ]
        );
        assert!(
            run.mid_requests
                .contains(&MidInput::Cancel(CancelTarget::Spec(SpecId(0))))
        );
        assert_eq!(run.spoken_text(), spoken(CHANGED), "after {pulled} events");
        assert_eq!(run.audio_samples, spoken(CHANGED).len() * 16);
        assert_eq!(run.stats.hits, 0);
        assert_eq!(run.stats.discards, 1);
        assert_eq!(run.stats.wasted_tokens, wasted, "after {pulled} events");
        assert_eq!(run.stats.saved, Duration::ZERO);
    }
    Ok(())
}

#[test]
fn a_long_turn_skips_speculation() -> Result<(), Error> {
    let script = vec![
        (0, SttEvent::SpeechStarted),
        (300, partial(QUESTION)),
        (9_900, SttEvent::SpeechStopped),
        (10_100, quiet()),
    ];
    let run = turn(&script, REPLY_EVENTS, 10_300, QUESTION)?;
    assert_eq!(
        run.user_texts(),
        vec![(TextKind::Final, QUESTION.to_owned(), false)]
    );
    assert_eq!(run.spoken_text(), spoken(QUESTION));
    assert_eq!(run.stats, SpeculationStats::default());
    assert_eq!(
        run.states,
        vec![TurnState::UserSpeaking, TurnState::AgentSpeaking]
    );

    let at_the_cap = vec![
        (0, SttEvent::SpeechStarted),
        (300, partial(QUESTION)),
        (9_800, SttEvent::SpeechStopped),
        (10_000, quiet()),
    ];
    let run = turn(&at_the_cap, REPLY_EVENTS, 10_300, QUESTION)?;
    assert_eq!(
        run.stats.hits, 1,
        "a turn of exactly the maximum speculates"
    );
    Ok(())
}

#[test]
fn speech_resuming_discards_then_a_longer_pause_promotes() -> Result<(), Error> {
    let mut pipeline = Pipeline::new(config());
    pipeline.hear(&paused_question())?;
    pipeline.pull(2)?;
    pipeline.hear(&[
        (900, SttEvent::SpeechStarted),
        (1_200, partial(CHANGED)),
        (1_300, SttEvent::SpeechStopped),
        (1_500, quiet()),
    ])?;
    pipeline.pull(1)?;
    pipeline.hear(&[(1_600, final_event(CHANGED))])?;
    let run = pipeline.end_of_turn(1_600, CHANGED)?;
    assert_eq!(
        run.user_texts(),
        vec![
            (TextKind::Partial, QUESTION.to_owned(), true),
            (TextKind::Partial, CHANGED.to_owned(), true),
        ]
    );
    assert_eq!(run.tts_before_end_of_turn, 0);
    assert_eq!(run.spoken_text(), spoken(CHANGED));
    assert_eq!(run.stats.started, 2);
    assert_eq!(run.stats.retries, 1);
    assert_eq!(run.stats.discards, 1);
    assert_eq!(run.stats.hits, 1);
    assert_eq!(run.stats.wasted_tokens, 2);
    assert_eq!(run.stats.saved, ms(100));
    assert_eq!(
        run.states,
        vec![
            TurnState::UserSpeaking,
            TurnState::Speculating,
            TurnState::UserSpeaking,
            TurnState::Speculating,
            TurnState::AgentSpeaking
        ]
    );
    Ok(())
}

proptest! {
    #[test]
    fn no_speculative_byte_reaches_tts_or_the_speaker_before_promotion(
        pulled in 0..=REPLY_EVENTS,
        matching in any::<bool>(),
        final_delay in 0_u64..2_000,
    ) {
        let final_text = if matching { QUESTION } else { CHANGED };
        let run = turn(&paused_question(), pulled, 800 + final_delay, final_text)
            .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        prop_assert_eq!(run.tts_before_end_of_turn, 0);
        prop_assert_eq!(run.audio_before_end_of_turn, 0);
        prop_assert_eq!(run.spoken_text(), spoken(final_text));
        prop_assert_eq!(run.stats.hits + run.stats.discards, 1);
        prop_assert_eq!(run.stats.saved, ms(final_delay) * u32::from(matching));
    }
}
