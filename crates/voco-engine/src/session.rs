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
    MidOutput, OverlapClass, SttEvent, TextKind, TtsOutput, TurnId, TurnSignal, TurnState,
};
use voco_vad::{TurnEndDecision, Vad, VadEvent};

use crate::hearing::{Hearing, Run, stt_failed};
use crate::microphone::{Echo, Gap, Microphone};
use crate::overlap::{Overlap, Pause, for_conversation};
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
    /// Reports that `turn` has begun, and times it from now on. The end of its speech may lie
    /// before the last mark of the turn before it, which a tracer refuses, so it gets a new one.
    fn begin(&mut self, turn: TurnId) {
        self.tracer = LatencyTracer::new(self.clock.clone(), NonZeroUsize::MIN);
        _ = self.tracer.begin(turn);
        self.events.push(EngineEvent::TurnStarted { turn_id: turn });
    }

    /// Reports what has been heard of the user's turn so far.
    fn transcribe(&mut self, hearing: &Hearing) {
        self.events.push(EngineEvent::Transcript {
            turn_id: hearing.turn,
            kind: TextKind::Partial,
            text: hearing.text(),
        });
    }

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
    /// With the number of the run that says it.
    Stt(usize, Item<SttEvent>),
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
    /// The user is listened to during replies as well.
    full_duplex: bool,
    playback: PlaybackBuffer,
    playback_rate: u32,
    talk: Talk,
    captured_at: Instant,
    /// Frames the endpointer has seen. They are the clock of what is heard, the stream time.
    frames: u64,
    /// Stream time at which the endpointer was last reset. It counts from there.
    reset_at: Duration,
    /// The latest audio that no run is getting, for the lead of the next one.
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
            full_duplex: echo.is_some(),
            talk: Talk {
                conversation: Conversation::with_overlap_config(for_conversation(
                    &engine.options.overlap,
                )),
                events: Vec::new(),
                tracer: LatencyTracer::new(clock.clone(), NonZeroUsize::MIN),
                clock,
                origin: now,
            },
            engine,
            microphone: Microphone::open(audio, echo),
            captured_at: now,
            frames: 0,
            reset_at: Duration::ZERO,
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
                return hearing
                    .poll_event(cx)
                    .map(|(run, item)| Input::Stt(run, item));
            }
            Phase::Replying(reply) => {
                if let Some(overlap) = &mut reply.overlap
                    && let Poll::Ready((run, item)) = overlap.hearing.poll_event(cx)
                {
                    return Poll::Ready(Input::Stt(run, item));
                }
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
            (Input::Stt(run, item), Phase::Hearing(hearing)) => {
                if hearing.on_event(run, item)? {
                    self.talk.transcribe(hearing);
                }
                self.answer_if_finished(now)
            }
            (Input::Stt(run, item), Phase::Replying(reply)) => {
                if let Some(overlap) = &mut reply.overlap {
                    overlap.hearing.on_event(run, item)?;
                }
                self.judge_overlap(now, false)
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

    /// Whether the microphone is being listened to. What it captures otherwise is ignored in half
    /// duplex. In full duplex it waits.
    fn is_open(&self, now: Instant) -> bool {
        match &self.phase {
            Phase::Listening => {
                self.full_duplex
                    || self
                        .replied_at
                        .is_none_or(|at| now - at >= self.engine.options.listen_delay)
            }
            Phase::Hearing(hearing) => hearing.closed_at.is_none(),
            Phase::Replying(reply) => {
                let next = self.frame_time(self.frames + 1);
                let admits = |overlap: &Overlap| overlap.admits(next, now);
                self.full_duplex && reply.overlap.as_ref().is_none_or(admits)
            }
        }
    }

    /// Whether the user is being listened to as the one who speaks, in a turn or over a reply. That
    /// goes on while a sound is kept that may still turn out to be the beginning of a turn.
    fn is_hearing(&self) -> bool {
        let hearing = match &self.phase {
            Phase::Listening => None,
            Phase::Hearing(hearing) => Some(&**hearing),
            Phase::Replying(reply) => reply.overlap.as_ref().map(|overlap| &overlap.hearing),
        };
        hearing.is_some_and(|hearing| hearing.closed_at.is_none() || hearing.unheard)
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
                self.reset_at = self.frame_time(self.frames);
                self.skipped = false;
            }
            self.hear(frame, now)?;
        }
        if !self.is_open(now) && !self.full_duplex {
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
        let hearing = self.is_hearing();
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
                if self.full_duplex || self.is_open(now) {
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
        let (started, stopped) = match event {
            Some(VadEvent::SpeechStarted { at }) => (Some(self.reset_at + at), None),
            Some(VadEvent::SpeechStopped { at }) => (None, Some(self.reset_at + at)),
            _ => (None, None),
        };
        let options = &self.engine.options;
        let mut kept = options
            .pre_roll
            .saturating_add(options.endpointer.min_speech())
            .saturating_add(self.frame_time(1));
        match &mut self.phase {
            Phase::Hearing(hearing) => {
                if started.is_some() {
                    hearing.speaks_again();
                }
                hearing.silence_from = stopped.or(hearing.silence_from);
                if hearing.is_fed() {
                    hearing.feed(frame)?;
                } else {
                    self.recent.push_back(frame);
                    if started.is_some() || hearing.unheard {
                        self.hear_more(started.unwrap_or(heard), heard)?;
                    }
                }
                return self.close_if_over(heard, now);
            }
            Phase::Replying(reply) => {
                if let Some(overlap) = &mut reply.overlap {
                    overlap.hearing.silence_from = stopped.or(overlap.hearing.silence_from);
                    if overlap.hearing.is_fed() {
                        overlap.hearing.feed(frame.clone())?;
                        let silence = stopped.map_or_else(
                            || self.engine.endpointer.pending_silence(),
                            |at| heard.saturating_sub(at),
                        );
                        overlap.heard(heard, silence, &options.overlap, now);
                        // The next run gets the silence at most of what this one has got.
                        kept = silence;
                    } else if overlap.hearing.unheard {
                        kept = Duration::MAX;
                    }
                }
            }
            Phase::Listening => {}
        }
        self.recent.push_back(frame);
        match (started, &self.phase) {
            (Some(at), Phase::Replying(_)) => self.start_overlap(at, heard, now),
            (Some(at), _) => self.start_turn(at, heard, now),
            _ => {
                self.keep_recent(kept);
                Ok(())
            }
        }
    }

    /// Closes the audio of the user's turn if they have been silent for long enough at stream time
    /// `heard`, up to which it has been listened to, or have spoken for too long.
    fn close_if_over(&mut self, heard: Duration, now: Instant) -> Result<(), TurnOutcome> {
        let waiting = self.waiting();
        let Phase::Hearing(hearing) = &mut self.phase else {
            return Ok(());
        };
        let silence = hearing
            .silence_from
            .map(|from| heard.saturating_sub(from))
            .unwrap_or_default();
        let over = hearing.silence_from.is_some()
            && self
                .engine
                .detector
                .decide(&hearing.text(), hearing.hint(), silence)
                == TurnEndDecision::EndOfTurn;
        let longest = self.engine.options.max_utterance;
        if !over && heard.saturating_sub(hearing.began) < longest {
            return Ok(());
        }
        let speech_end = now.checked_sub(silence + waiting).unwrap_or(now);
        self.talk.mark(hearing.turn, Mark::SpeechEnd, speech_end);
        self.talk.mark(hearing.turn, Mark::EndpointDecision, now);
        hearing.close(now);
        // A user who was cut off at the longest utterance is still speaking, and the endpointer
        // has to say so again.
        self.skipped = hearing.silence_from.is_none();
        self.answer_if_finished(now)
    }

    /// Forgets all but the latest audio of this length.
    fn keep_recent(&mut self, length: Duration) {
        while self.frame_time(self.recent.len() as u64) > length {
            self.recent.pop_front();
        }
    }

    fn vad_failed(&mut self, error: Error) -> Result<(), TurnOutcome> {
        let reported = std::mem::replace(&mut self.vad_failing, true);
        if self.is_hearing() {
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

    /// How long ago the frame that was last listened to was captured: the length of what waits.
    fn waiting(&self) -> Duration {
        self.frame_time(self.microphone.waiting(self.engine.frame_len) as u64)
    }

    /// Starts a turn for speech that began at stream time `began` and is now at `heard`.
    fn start_turn(
        &mut self,
        began: Duration,
        heard: Duration,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        self.talk
            .conversation
            .stt_event(self.talk.time(now), &SttEvent::SpeechStarted)
            .map_err(stt_failed)?;
        let Some(turn) = self.talk.conversation.current_turn() else {
            return Ok(());
        };
        self.talk.begin(turn);
        let hearing = Hearing::new(turn, began, self.start_run(began, heard)?);
        self.phase = Phase::Hearing(Box::new(hearing));
        Ok(())
    }

    /// Ends the turn with `outcome` and starts the next, as [`Session::start_turn`] does. If
    /// `outcome` has already begun the next one, the speech is part of that. An `Err` instead
    /// would lose the speech: its beginning is reported only once.
    fn start_next_turn(
        &mut self,
        outcome: TurnOutcome,
        began: Duration,
        heard: Duration,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        self.end_turn(outcome).map_err(stt_failed)?;
        let Phase::Hearing(hearing) = &mut self.phase else {
            return self.start_turn(began, heard, now);
        };
        hearing.speaks_again();
        self.hear_more(began, heard)
    }

    /// Hears the rest of a turn whose last run gets no more audio. That goes on at stream time
    /// `began` and is now at `heard`.
    fn hear_more(&mut self, began: Duration, heard: Duration) -> Result<(), TurnOutcome> {
        let run = self.start_run(began, heard)?;
        if let Phase::Hearing(hearing) = &mut self.phase {
            hearing.add_run(run);
        }
        Ok(())
    }

    /// Starts a run for speech that began at stream time `began` and is now at `heard`.
    fn start_run(&mut self, began: Duration, heard: Duration) -> Result<Run, TurnOutcome> {
        // Speech that no run has got yet is all needed, wherever this began.
        if !matches!(&self.phase, Phase::Hearing(hearing) if hearing.unheard) {
            let lead = heard.saturating_sub(began);
            self.keep_recent(lead.saturating_add(self.engine.options.pre_roll));
        }
        Run::start(
            &*self.engine.stt,
            self.recent.drain(..),
            self.microphone.waiting(self.engine.frame_len),
            self.engine.frame_len,
        )
    }

    /// Pauses the reply for a sound that began at stream time `began` and is now at `heard`.
    fn start_overlap(
        &mut self,
        began: Duration,
        heard: Duration,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        let since_began = heard.saturating_sub(began) + self.waiting();
        // An earlier sound whose transcript is not there yet does not get to wait for it.
        if let Err(outcome) = self.judge_overlap(now, true) {
            return self.start_next_turn(outcome, began, heard, now);
        }
        let Phase::Replying(reply) = &mut self.phase else {
            return Ok(());
        };
        let turn = reply.turn;
        let pause = Pause::new(self.playback.clone());
        reply.follow_playback(&mut self.talk, now)?;
        if reply.is_over() {
            // Nothing is left to interrupt, so this is the user's next turn.
            drop(pause);
            return self.start_next_turn(TurnOutcome::Completed, began, heard, now);
        }
        let silent_after = reply.heard_in_last(since_began, now);
        self.talk
            .conversation
            .handle(TurnSignal::SpeechStarted)
            .map_err(stt_failed)?;
        let hearing = Hearing::new(turn, began, self.start_run(began, heard)?);
        if let Phase::Replying(reply) = &mut self.phase {
            reply.overlap = Some(Overlap::new(hearing, pause, silent_after, heard, now));
        }
        Ok(())
    }

    /// Goes on with a paused reply or ends it, once it is clear what the sound over it is.
    /// `last_call` decides that from what is known by now, if the sound has stopped.
    fn judge_overlap(&mut self, now: Instant, last_call: bool) -> Result<(), TurnOutcome> {
        let Phase::Replying(reply) = &mut self.phase else {
            return Ok(());
        };
        let Some(overlap) = &reply.overlap else {
            return Ok(());
        };
        for (at, input) in overlap.report(&self.engine.options, now, last_call) {
            let step = self.talk.conversation.overlap(at, input);
            if let Some(class) = step.map_err(stt_failed)?.overlap {
                self.talk.events.push(EngineEvent::Overlap {
                    turn_id: reply.turn,
                    class,
                    counts: self.talk.conversation.overlap_counts(),
                    silent_after: overlap.silent_after,
                });
                if class == OverlapClass::Interruption {
                    return Err(TurnOutcome::Interrupted);
                }
                reply.resume(now);
                break;
            }
        }
        Ok(())
    }

    fn answer_if_finished(&mut self, now: Instant) -> Result<(), TurnOutcome> {
        let Phase::Hearing(hearing) = &self.phase else {
            return Ok(());
        };
        match hearing.finished()? {
            Some(text) => self.answer(&text, now),
            None => Ok(()),
        }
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
        self.judge_overlap(now, false)?;
        let options = &self.engine.options;
        let wait = |since: Instant, stage, limit| {
            if now - since < limit {
                Ok(())
            } else {
                Err(TurnOutcome::TimedOut { stage, limit })
            }
        };
        if self.is_hearing() {
            wait(
                self.captured_at,
                EngineStage::Capture,
                options.capture_limit,
            )?;
        }
        match &mut self.phase {
            Phase::Listening => Ok(()),
            Phase::Hearing(hearing) => hearing
                .closed_at
                .map_or(Ok(()), |at| wait(at, EngineStage::Stt, options.stt_limit)),
            Phase::Replying(reply) => {
                reply.on_tick(&*self.engine.tts, options, &mut self.talk, now)
            }
        }
    }

    /// Lets go of the turn's stages, returns the conversation to listening and reports the turn.
    /// What interrupted a reply is the next turn, and so is a sound over a reply that failed: it is
    /// not known yet whether that was an interruption.
    fn end_turn(&mut self, outcome: TurnOutcome) -> Result<(), Error> {
        let now = Instant::now();
        let Some(mut turn) = self.talk.conversation.current_turn() else {
            return Ok(());
        };
        // The rest of an utterance that failed is not a new one, so it waits for a silence.
        let forgets = if self.full_duplex {
            matches!(
                outcome,
                TurnOutcome::TimedOut {
                    stage: EngineStage::Capture,
                    ..
                }
            )
        } else {
            !self.is_open(now) || !matches!(outcome, TurnOutcome::Failed { .. })
        };
        let mut next = None;
        if let Phase::Replying(mut reply) = std::mem::replace(&mut self.phase, Phase::Listening) {
            // An interruption has already begun the next turn.
            turn = reply.turn;
            if outcome != TurnOutcome::Completed {
                reply.silence(&mut self.talk, now);
            }
            if reply.has_played() {
                self.replied_at = Some(now);
            }
            if outcome == TurnOutcome::Interrupted || is_failed_reply(&outcome) {
                next = reply.overlap.map(Overlap::into_hearing);
            }
        }
        if forgets {
            self.ignore_captured();
        }
        let conversation = &mut self.talk.conversation;
        let state = conversation.state();
        if matches!(state, TurnState::AgentSpeaking | TurnState::AgentPaused)
            && outcome != TurnOutcome::Completed
        {
            // An interruption keeps only the heard text. It also opens a turn, closed below.
            conversation.handle(TurnSignal::InterruptionConfirmed)?;
        }
        if next.is_none() {
            if conversation.state() == TurnState::UserSpeaking {
                conversation.handle(TurnSignal::EndOfTurn)?;
            }
            conversation.handle(TurnSignal::AgentFinished)?;
        }
        self.talk.events.push(EngineEvent::TurnEnded {
            turn_id: turn,
            outcome,
            trace: self.talk.tracer.turns().last().copied(),
        });
        if let Some(hearing) = next {
            self.go_on_hearing(hearing);
        }
        Ok(())
    }

    /// Goes on with what has been heard of a sound over the reply, in the turn that it has begun.
    fn go_on_hearing(&mut self, mut hearing: Hearing) {
        let Some(turn) = self.talk.conversation.current_turn() else {
            return;
        };
        hearing.turn = turn;
        self.talk.begin(turn);
        if !hearing.text().is_empty() {
            self.talk.transcribe(&hearing);
        }
        if hearing.is_fed() {
            // The run has all of it. The next one must not get it again.
            self.recent.clear();
        }
        self.phase = Phase::Hearing(Box::new(hearing));
    }
}

/// Whether a stage that makes the reply has failed or kept the engine waiting for too long.
fn is_failed_reply(outcome: &TurnOutcome) -> bool {
    matches!(
        outcome,
        TurnOutcome::Failed { stage, .. } | TurnOutcome::TimedOut { stage, .. }
            if matches!(stage, EngineStage::Mid | EngineStage::Tts | EngineStage::Playback)
    )
}
