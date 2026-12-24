use std::collections::VecDeque;
use std::future::poll_fn;
use std::num::NonZeroUsize;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::StreamExt;
use tokio::task::consume_budget;
use tokio::time::{Instant, Interval, MissedTickBehavior, interval};
use voco_aec::Aec;
use voco_audio::{AudioEngine, CAPTURE_SAMPLE_RATE, PlaybackBuffer};
use voco_core::{
    CancelToken, Conversation, Error, History, LatencyTracer, ManualClock, Mark, MidInput,
    MidOutput, SttEvent, TextKind, TtsOutput, TurnId, TurnSignal, TurnState,
};
use voco_vad::{TurnEndDecision, Vad, VadEvent};

use crate::hearing::Hearing;
use crate::microphone::{Echo, Gap, Microphone};
use crate::parts::Parts;
use crate::reply::{Item, Reply};
use crate::{EngineEvent, EngineStage, TurnOutcome};

/// How often the microphone, the speaker, the limits and the stop token are looked at.
const TICK: Duration = Duration::from_millis(10);

/// A token for one stage's run that is cancelled when the run is let go of.
#[derive(Default)]
pub(crate) struct CancelOnDrop(CancelToken);

impl CancelOnDrop {
    pub(crate) fn token(&self) -> CancelToken {
        self.0.clone()
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// What is known about the conversation, whichever side is speaking.
pub(crate) struct Talk {
    pub(crate) conversation: Conversation,
    pub(crate) events: Vec<EngineEvent>,
    tracer: LatencyTracer<ManualClock>,
    clock: ManualClock,
    origin: Instant,
}

impl Talk {
    pub(crate) fn time(&self, at: Instant) -> Duration {
        at - self.origin
    }

    /// Records `mark` at a time that may lie in the past, as the end of speech does when it is
    /// recognised. The tracer refuses only a time before the last mark, which costs that mark.
    pub(crate) fn mark(&mut self, turn: TurnId, mark: Mark, at: Instant) {
        self.clock.set(self.time(at));
        _ = self.tracer.record(turn, mark);
    }
}

enum Phase {
    Listening,
    Hearing(Box<Hearing>),
    Replying(Box<Reply>),
}

enum Input {
    Tick,
    Stt(Item<SttEvent>),
    Mid(Item<MidOutput>),
    Tts(Item<TtsOutput>),
}

/// One call of an engine's `run`. Dropping it leaves nothing running or queued.
///
/// A step's `Err` ends the turn, well or badly.
pub(crate) struct Session<'a, V: Vad, A: Aec> {
    phase: Phase,
    engine: &'a mut Parts<V>,
    microphone: Microphone<'a, A>,
    playback: PlaybackBuffer,
    playback_rate: u32,
    talk: Talk,
    captured_at: Instant,
    /// Frames the endpointer has seen since its reset.
    frames: u64,
    /// The latest audio while listening, for the lead of an utterance.
    recent: VecDeque<Vec<f32>>,
    /// When the last reply that was heard ended. The microphone is ignored for a while after it.
    replied_at: Option<Instant>,
    /// Audio was thrown away, so the endpointer has to start afresh.
    skipped: bool,
    vad_failing: bool,
}

impl<V: Vad, A: Aec> Drop for Session<'_, V, A> {
    fn drop(&mut self) {
        self.playback.flush();
    }
}

impl<'a, V: Vad, A: Aec> Session<'a, V, A> {
    pub(crate) fn new(
        engine: &'a mut Parts<V>,
        audio: &'a mut AudioEngine,
        echo: Option<&'a mut Echo<A>>,
    ) -> Self {
        let now = Instant::now();
        let clock = ManualClock::new();
        Self {
            phase: Phase::Listening,
            playback: audio.playback(),
            playback_rate: audio.playback_sample_rate(),
            engine,
            microphone: Microphone::open(audio, echo),
            talk: Talk {
                conversation: Conversation::new(),
                events: Vec::new(),
                tracer: LatencyTracer::new(clock.clone(), NonZeroUsize::MIN),
                clock,
                origin: now,
            },
            captured_at: now,
            frames: 0,
            recent: VecDeque::new(),
            replied_at: None,
            skipped: true,
            vad_failing: false,
        }
    }

    pub(crate) async fn run(
        mut self,
        stop: &CancelToken,
        mut on_event: impl FnMut(EngineEvent),
    ) -> Result<History, Error> {
        let mut tick = interval(TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            // Stages that are always ready would otherwise never let the runtime move its clock.
            consume_budget().await;
            let stopped = stop.is_cancelled();
            if stopped {
                self.end_turn(TurnOutcome::Stopped)?;
            } else {
                let input = poll_fn(|cx| self.poll_input(cx, &mut tick)).await;
                // The stop may have come while a stage was computing, whose result is then too late.
                if stop.is_cancelled() {
                    continue;
                }
                if let Err(outcome) = self.step(input, Instant::now()) {
                    self.end_turn(outcome)?;
                }
            }
            self.talk.events.drain(..).for_each(&mut on_event);
            if stopped {
                return Ok(self.talk.conversation.history().clone());
            }
        }
    }

    fn poll_input(&mut self, cx: &mut Context<'_>, tick: &mut Interval) -> Poll<Input> {
        if tick.poll_tick(cx).is_ready() {
            return Poll::Ready(Input::Tick);
        }
        match &mut self.phase {
            Phase::Listening => {}
            Phase::Hearing(hearing) => {
                if let Some(events) = &mut hearing.events {
                    return events.poll_next_unpin(cx).map(Input::Stt);
                }
            }
            Phase::Replying(reply) => {
                if let Some(tts) = reply.tts()
                    && let Poll::Ready(item) = tts.poll_next_unpin(cx)
                {
                    return Poll::Ready(Input::Tts(item));
                }
                if let Some(mid) = reply.mid() {
                    return mid.poll_next_unpin(cx).map(Input::Mid);
                }
            }
        }
        Poll::Pending
    }

    fn step(&mut self, input: Input, now: Instant) -> Result<(), TurnOutcome> {
        let tts = &*self.engine.tts;
        match (input, &mut self.phase) {
            (Input::Tick, _) => {
                self.capture(now)?;
                self.check(now)
            }
            (Input::Stt(item), Phase::Hearing(hearing)) => {
                match hearing.on_event(item, &mut self.talk)? {
                    Some(text) => self.answer(&text, now),
                    None => Ok(()),
                }
            }
            (Input::Mid(item), Phase::Replying(reply)) => {
                reply.on_mid(item, tts, &mut self.talk, now)
            }
            (Input::Tts(item), Phase::Replying(reply)) => {
                reply.on_tts(item, tts, &mut self.talk, now)
            }
            _ => Ok(()),
        }
    }

    /// Whether the microphone is being listened to.
    fn is_open(&self, now: Instant) -> bool {
        match &self.phase {
            Phase::Listening => self
                .replied_at
                .is_none_or(|at| now - at >= self.engine.options.listen_delay),
            Phase::Hearing(hearing) => hearing.closed_at.is_none(),
            Phase::Replying(_) => false,
        }
    }

    /// Forgets all audio up to now.
    fn ignore_captured(&mut self) {
        // Read all the same: an echo canceller has to hear what is ignored.
        if let Err(Gap::Refused { error, repeated }) = self.microphone.read() {
            self.aec_failed(error, repeated);
        }
        self.microphone.clear();
        self.recent.clear();
        self.skipped = true;
    }

    fn capture(&mut self, now: Instant) -> Result<(), TurnOutcome> {
        match self.microphone.read() {
            Ok(0) => {}
            Ok(_) => self.captured_at = now,
            Err(gap) => return self.go_on_after(gap, now),
        }
        while self.is_open(now)
            && let Some(frame) = self.microphone.frame(self.engine.frame_len)
        {
            if self.skipped {
                self.engine.endpointer.reset();
                self.frames = 0;
                self.skipped = false;
            }
            self.hear(frame, now)?;
        }
        if !self.is_open(now) {
            self.ignore_captured();
        }
        Ok(())
    }

    /// Goes on after a gap in the audio. The queued audio from before the gap is dropped too, as
    /// speech cut off by the gap would give a wrong transcript.
    fn go_on_after(&mut self, gap: Gap, now: Instant) -> Result<(), TurnOutcome> {
        // An endpointer that was following speech keeps doing so, which ignores the rest of it.
        self.skipped |= !self.engine.endpointer.is_speaking();
        self.recent.clear();
        let open = self.is_open(now);
        let hearing = open && matches!(self.phase, Phase::Hearing(_));
        match gap {
            Gap::Lost(samples) if hearing => Err(TurnOutcome::Failed {
                stage: EngineStage::Capture,
                error: Error::Backend(format!("{samples} samples of audio were lost")),
            }),
            Gap::Refused { error, .. } if hearing => Err(TurnOutcome::Failed {
                stage: EngineStage::Aec,
                error,
            }),
            Gap::Lost(samples) => {
                if open {
                    self.talk.events.push(EngineEvent::CaptureLost { samples });
                }
                Ok(())
            }
            Gap::Refused { error, repeated } => {
                self.aec_failed(error, repeated);
                Ok(())
            }
        }
    }

    fn aec_failed(&mut self, error: Error, repeated: bool) {
        if !repeated {
            self.talk.events.push(EngineEvent::AecFailed { error });
        }
    }

    fn hear(&mut self, frame: Vec<f32>, now: Instant) -> Result<(), TurnOutcome> {
        let event = match self.engine.endpointer.push(&frame) {
            Ok(event) => event,
            Err(error) => return self.vad_failed(Error::Backend(error.to_string())),
        };
        self.vad_failing = false;
        self.frames += 1;
        let heard = self.frame_time(self.frames);
        let options = &self.engine.options;
        let Phase::Hearing(hearing) = &mut self.phase else {
            self.recent.push_back(frame);
            if let Some(VadEvent::SpeechStarted { at }) = event {
                return self.start_turn(at, heard, now);
            }
            let kept = options
                .pre_roll
                .saturating_add(options.endpointer.min_speech())
                .saturating_add(self.frame_time(1));
            while self.frame_time(self.recent.len() as u64) > kept {
                self.recent.pop_front();
            }
            return Ok(());
        };
        hearing.feed(frame)?;
        match event {
            Some(VadEvent::SpeechStarted { .. }) => {
                hearing.silence_from = None;
                hearing.hint = None;
            }
            Some(VadEvent::SpeechStopped { at }) => hearing.silence_from = Some(at),
            _ => {}
        }
        let silence = hearing
            .silence_from
            .map(|from| heard.saturating_sub(from))
            .unwrap_or_default();
        let over = hearing.silence_from.is_some()
            && self
                .engine
                .detector
                .decide(&hearing.text(), hearing.hint, silence)
                == TurnEndDecision::EndOfTurn;
        if !over && heard.saturating_sub(hearing.began) < options.max_utterance {
            return Ok(());
        }
        let speech_end = now.checked_sub(silence).unwrap_or(now);
        match hearing.close(&mut self.talk, speech_end, now)? {
            Some(text) => self.answer(&text, now),
            None => Ok(()),
        }
    }

    fn vad_failed(&mut self, error: Error) -> Result<(), TurnOutcome> {
        let reported = std::mem::replace(&mut self.vad_failing, true);
        if matches!(self.phase, Phase::Hearing(_)) {
            return Err(TurnOutcome::Failed {
                stage: EngineStage::Vad,
                error,
            });
        }
        if !reported {
            self.talk.events.push(EngineEvent::VadFailed { error });
        }
        Ok(())
    }

    fn frame_time(&self, frames: u64) -> Duration {
        let samples = frames * self.engine.frame_len as u64;
        let rate = u64::from(CAPTURE_SAMPLE_RATE);
        Duration::from_secs(samples / rate)
            + Duration::from_nanos(samples % rate * 1_000_000_000 / rate)
    }

    /// Starts a turn for speech that began at stream time `began` and is now at `heard`.
    fn start_turn(
        &mut self,
        began: Duration,
        heard: Duration,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        let failed = |error| TurnOutcome::Failed {
            stage: EngineStage::Stt,
            error,
        };
        self.talk
            .conversation
            .stt_event(self.talk.time(now), &SttEvent::SpeechStarted)
            .map_err(failed)?;
        let Some(turn) = self.talk.conversation.current_turn() else {
            return Ok(());
        };
        _ = self.talk.tracer.begin(turn);
        self.talk
            .events
            .push(EngineEvent::TurnStarted { turn_id: turn });
        let lead = heard
            .saturating_sub(began)
            .saturating_add(self.engine.options.pre_roll);
        while self.frame_time(self.recent.len() as u64) > lead {
            self.recent.pop_front();
        }
        let hearing = Hearing::start(
            &*self.engine.stt,
            turn,
            began,
            self.recent.drain(..),
            self.engine.frame_len,
        )?;
        self.phase = Phase::Hearing(Box::new(hearing));
        Ok(())
    }

    /// Sends the finished utterance to the middle.
    fn answer(&mut self, text: &str, now: Instant) -> Result<(), TurnOutcome> {
        let Some(turn) = self.talk.conversation.current_turn() else {
            return Ok(());
        };
        self.talk.mark(turn, Mark::SttFinal, now);
        if text.is_empty() {
            return Err(TurnOutcome::NoSpeech);
        }
        self.talk.events.push(EngineEvent::Transcript {
            turn_id: turn,
            kind: TextKind::Final,
            text: text.to_owned(),
        });
        // The end of the turn adds `text` to the history, and the middle gets it on its own.
        let earlier = self.talk.conversation.history().clone();
        let step = self
            .talk
            .conversation
            .end_of_turn(self.talk.time(now), text)
            .map_err(|error| TurnOutcome::Failed {
                stage: EngineStage::Mid,
                error,
            })?;
        let mut request = step.mid_input;
        if !earlier.is_empty() {
            request.insert(0, MidInput::History(earlier));
        }
        self.phase = Phase::Replying(Box::new(Reply::start(
            self.engine,
            turn,
            request,
            self.playback.clone(),
            self.playback_rate,
            &mut self.talk,
            now,
        )));
        Ok(())
    }

    fn check(&mut self, now: Instant) -> Result<(), TurnOutcome> {
        let options = &self.engine.options;
        let (since, stage, limit) = match &mut self.phase {
            Phase::Listening => return Ok(()),
            Phase::Replying(reply) => {
                return reply.on_tick(&*self.engine.tts, options, &mut self.talk, now);
            }
            Phase::Hearing(hearing) => match hearing.closed_at {
                Some(at) => (at, EngineStage::Stt, options.stt_limit),
                None => (
                    self.captured_at,
                    EngineStage::Capture,
                    options.capture_limit,
                ),
            },
        };
        if now - since >= limit {
            return Err(TurnOutcome::TimedOut { stage, limit });
        }
        Ok(())
    }

    /// Lets go of the turn's stages, returns the conversation to listening and reports the turn.
    fn end_turn(&mut self, outcome: TurnOutcome) -> Result<(), Error> {
        let now = Instant::now();
        let Some(turn) = self.talk.conversation.current_turn() else {
            return Ok(());
        };
        let was_open = self.is_open(now);
        if let Phase::Replying(mut reply) = std::mem::replace(&mut self.phase, Phase::Listening) {
            if outcome != TurnOutcome::Completed {
                reply.silence(&mut self.talk, now);
            }
            if reply.has_played() {
                self.replied_at = Some(now);
            }
        }
        // The rest of an utterance that failed is not a new one, so it waits for a silence.
        if !was_open || !matches!(outcome, TurnOutcome::Failed { .. }) {
            self.ignore_captured();
        }
        let conversation = &mut self.talk.conversation;
        if conversation.state() == TurnState::AgentSpeaking && outcome != TurnOutcome::Completed {
            // An interruption keeps only the heard text. It also opens a turn, closed below.
            conversation.handle(TurnSignal::InterruptionConfirmed)?;
        }
        if conversation.state() == TurnState::UserSpeaking {
            conversation.handle(TurnSignal::EndOfTurn)?;
        }
        conversation.handle(TurnSignal::AgentFinished)?;
        self.talk.events.push(EngineEvent::TurnEnded {
            turn_id: turn,
            outcome,
            trace: self.talk.tracer.turns().last().copied(),
        });
        Ok(())
    }
}
