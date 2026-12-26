use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use futures::channel::mpsc::{Sender, channel};
use futures::{StreamExt, stream};
use tokio::time::Instant;
use voco_audio::{PlaybackBuffer, Resampler};
use voco_core::{
    AudioFrame, Error, Event, EventBus, EventStream, Mark, MidInput, MidOutput, PlayedUpTo,
    TextChunker, Tts, TtsInput, TtsOutput, TurnGate, TurnId,
};
use voco_vad::Vad;

use crate::overlap::Overlap;
use crate::parts::Parts;
use crate::session::{CancelOnDrop, Talk};
use crate::{EngineEvent, EngineOptions, EngineStage, TurnOutcome};

/// Phrases the text-to-speech stage may leave unread before the middle is held back.
const PHRASES_AHEAD: usize = 8;

fn failed(stage: EngineStage) -> impl Fn(Error) -> TurnOutcome {
    move |error| TurnOutcome::Failed { stage, error }
}

fn broken(stage: EngineStage, text: &str) -> TurnOutcome {
    failed(stage)(Error::Backend(text.into()))
}

/// The agent's side of a turn, from the request to the middle to the last sample played.
pub(crate) struct Reply {
    cancel: CancelOnDrop,
    pub(crate) turn: TurnId,
    /// `None` once the middle is done.
    mid: Option<EventStream<MidOutput>>,
    mid_gate: TurnGate,
    chunker: TextChunker,
    /// Input the text-to-speech stage has had no room for.
    unsent: VecDeque<TtsInput>,
    /// Set from the first phrase until the stage has spoken everything.
    tts: Option<EventStream<TtsOutput>>,
    tts_input: Option<Sender<Event<TtsInput>>>,
    tts_gate: TurnGate,
    bus: EventBus,
    flushed: bool,
    playback: PlaybackBuffer,
    device_rate: u32,
    resampler: Option<(u32, Resampler)>,
    /// Audio at the device's rate that playback has had no room for.
    unplayed: Vec<f32>,
    /// Samples taken from the voice, at its own rate.
    spoken: u64,
    /// Samples given to playback.
    queued: u64,
    /// The playback counter when the reply began.
    base: u64,
    played: u64,
    began: Instant,
    /// When the middle last gave text, or was last held back.
    mid_since: Instant,
    tts_since: Instant,
    playback_since: Instant,
    /// When the reply began to be heard, or went on after its last pause or after it had run out of
    /// audio. `None` while there is nothing to play.
    playing_since: Option<Instant>,
    /// When the reply was heard before that, since its last pause.
    heard: Vec<Range<Instant>>,
    /// The sound that holds the reply up.
    pub(crate) overlap: Option<Overlap>,
}

/// One item of a stage's stream, or its end.
pub(crate) type Item<T> = Option<Result<Event<T>, Error>>;

impl Reply {
    pub(crate) fn start<V: Vad>(
        engine: &Parts<V>,
        turn: TurnId,
        request: Vec<MidInput>,
        playback: PlaybackBuffer,
        device_rate: u32,
        talk: &mut Talk,
        now: Instant,
    ) -> Self {
        let mut bus = EventBus::new();
        let request: Vec<_> = request.into_iter().map(|i| bus.emit(turn, i)).collect();
        let cancel = CancelOnDrop::default();
        talk.mark(turn, Mark::MidRequest, now);
        Self {
            mid: Some(
                engine
                    .mid
                    .run(stream::iter(request).boxed(), cancel.token()),
            ),
            cancel,
            turn,
            mid_gate: TurnGate::new(),
            chunker: TextChunker::new(engine.options.chunker.clone()),
            unsent: VecDeque::new(),
            tts: None,
            tts_input: None,
            tts_gate: TurnGate::new(),
            bus: EventBus::new(),
            flushed: false,
            base: playback.played_frames(),
            playback,
            device_rate,
            resampler: None,
            unplayed: Vec::new(),
            spoken: 0,
            queued: 0,
            played: 0,
            began: now,
            mid_since: now,
            tts_since: now,
            playback_since: now,
            playing_since: None,
            heard: Vec::new(),
            overlap: None,
        }
    }

    /// The middle's stream, unless text already waits for the text-to-speech stage.
    pub(crate) fn mid(&mut self) -> Option<&mut EventStream<MidOutput>> {
        self.mid.as_mut().filter(|_| self.unsent.is_empty())
    }

    /// The text-to-speech stream, unless audio already waits for playback.
    pub(crate) fn tts(&mut self) -> Option<&mut EventStream<TtsOutput>> {
        self.tts.as_mut().filter(|_| self.unplayed.is_empty())
    }

    pub(crate) fn has_played(&self) -> bool {
        self.played > 0
    }

    pub(crate) fn on_mid(
        &mut self,
        item: Item<MidOutput>,
        tts: &dyn Tts,
        talk: &mut Talk,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        let stage = EngineStage::Mid;
        let Some(event) = item.transpose().map_err(failed(stage))? else {
            return Err(broken(stage, "it ended before its reply was done"));
        };
        if event.turn_id != self.turn || !self.mid_gate.admit(&event) {
            return Ok(());
        }
        match event.kind {
            MidOutput::TextDelta { text } if !text.is_empty() => {
                self.mid_since = now;
                talk.mark(self.turn, Mark::FirstMidToken, now);
                let phrases = self.chunker.push(talk.time(now), &text);
                self.unsent.extend(phrases.into_iter().map(TtsInput::from));
            }
            MidOutput::Done { .. } => {
                self.mid = None;
                self.unsent.extend(self.chunker.flush().map(TtsInput::from));
                if self.tts.is_some() || !self.unsent.is_empty() {
                    self.unsent.push_back(TtsInput::Flush);
                }
            }
            MidOutput::Error { message } => return Err(failed(stage)(Error::Backend(message))),
            MidOutput::ToolCall(call) => {
                return Err(failed(stage)(Error::Unsupported(format!(
                    "the engine runs no tools, and {} was called",
                    call.name
                ))));
            }
            _ => {}
        }
        self.send_text(tts, talk, now)
    }

    pub(crate) fn on_tts(
        &mut self,
        item: Item<TtsOutput>,
        tts: &dyn Tts,
        talk: &mut Talk,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        let stage = EngineStage::Tts;
        let Some(event) = item.transpose().map_err(failed(stage))? else {
            return Err(broken(stage, "it ended before its speech was done"));
        };
        if event.turn_id != self.turn || !self.tts_gate.admit(&event) {
            return Ok(());
        }
        let speaks = talk
            .conversation
            .agent_audio(&event)
            .map_err(failed(stage))?;
        match event.kind {
            TtsOutput::Audio { frame, .. } if speaks && !frame.samples.is_empty() => {
                self.tts_since = now;
                talk.mark(self.turn, Mark::FirstTtsAudio, now);
                self.resample(&frame)?;
            }
            TtsOutput::Done if self.flushed => {
                self.tts = None;
                let Some((_, resampler)) = &mut self.resampler else {
                    return Err(broken(stage, "it was done without any audio"));
                };
                let tail = resampler.finish().map_err(audio_failed)?;
                self.unplayed.extend(tail);
            }
            _ => {}
        }
        self.send_audio();
        self.send_text(tts, talk, now)
    }

    /// Moves everything on that waits, and ends the turn when the reply has played or a wait
    /// has lasted too long.
    pub(crate) fn on_tick(
        &mut self,
        tts: &dyn Tts,
        options: &EngineOptions,
        talk: &mut Talk,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        // Text that waits only because the middle is held back has not stalled.
        if now - self.mid_since >= self.chunker.config().max_idle()
            && let Some(phrase) = self.chunker.tick(talk.time(now))
        {
            self.unsent.push_back(phrase.into());
        }
        self.send_text(tts, talk, now)?;
        self.send_audio();
        self.follow_playback(talk, now)?;
        let paused = self.overlap.is_some();
        if !paused {
            if self.is_over() {
                return Err(TurnOutcome::Completed);
            }
            if now - self.began >= options.max_reply {
                return Err(TurnOutcome::TimedOut {
                    stage: self.unfinished(),
                    limit: options.max_reply,
                });
            }
        }
        let mid_waits = self.mid.is_some() && self.unsent.is_empty();
        let tts_waits = self.tts.is_some()
            && self.unplayed.is_empty()
            && (self.flushed || !self.unsent.is_empty());
        let playback_waits = !paused && !self.is_drained();
        for (waits, since, stage, limit) in [
            (
                mid_waits,
                &mut self.mid_since,
                EngineStage::Mid,
                options.mid_limit,
            ),
            (
                tts_waits,
                &mut self.tts_since,
                EngineStage::Tts,
                options.tts_limit,
            ),
            (
                playback_waits,
                &mut self.playback_since,
                EngineStage::Playback,
                options.playback_limit,
            ),
        ] {
            if !waits {
                *since = now;
            } else if now - *since >= limit {
                return Err(TurnOutcome::TimedOut { stage, limit });
            }
        }
        Ok(())
    }

    /// Goes on with a paused reply. The time it stood still does not count towards its length.
    pub(crate) fn resume(&mut self, now: Instant) {
        if let Some(overlap) = self.overlap.take() {
            self.began += now - overlap.paused_at;
            self.playing_since = self.playing_since.and(Some(now));
            self.heard.clear();
        }
    }

    /// For how much of the last `length` the reply has been heard, without its last pause and what
    /// was before it.
    pub(crate) fn heard_in_last(&self, length: Duration, now: Instant) -> Duration {
        let from = now.checked_sub(length).unwrap_or(self.began);
        let latest = self.playing_since.map(|since| since..now);
        let stretches = self.heard.iter().cloned().chain(latest);
        stretches
            .map(|Range { start, end }| end.saturating_duration_since(start.max(from)))
            .sum()
    }

    /// Whether the stages are done and everything has played.
    pub(crate) fn is_over(&self) -> bool {
        self.mid.is_none()
            && self.unsent.is_empty()
            && self.tts.is_none()
            && self.unplayed.is_empty()
            && self.is_drained()
    }

    /// The device empties the queue before it counts, so only the count tells what has played.
    fn is_drained(&self) -> bool {
        self.played >= self.queued
    }

    /// Drops the audio not yet played and takes a last look at how far playback came.
    pub(crate) fn silence(&mut self, talk: &mut Talk, now: Instant) {
        self.playback.flush();
        _ = self.follow_playback(talk, now);
    }

    /// The first stage that is not done.
    fn unfinished(&self) -> EngineStage {
        if self.mid.is_some() {
            EngineStage::Mid
        } else if self.tts.is_some() {
            EngineStage::Tts
        } else {
            EngineStage::Playback
        }
    }

    fn send_text(
        &mut self,
        tts: &dyn Tts,
        talk: &mut Talk,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        while let Some(input) = self.unsent.front() {
            if self.tts.is_none() {
                let (sender, input) = channel(PHRASES_AHEAD);
                self.tts = Some(tts.run(input.boxed(), self.cancel.token()));
                self.tts_input = Some(sender);
                talk.mark(self.turn, Mark::TtsRequest, now);
            }
            let Some(sender) = &mut self.tts_input else {
                break;
            };
            // A send that is refused uses up a number, which the rising-order rule allows.
            if sender
                .try_send(self.bus.emit(self.turn, input.clone()))
                .is_err()
            {
                break;
            }
            self.tts_since = now;
            match self.unsent.pop_front() {
                Some(TtsInput::Text { delta }) => {
                    talk.conversation
                        .agent_text(&delta)
                        .map_err(failed(EngineStage::Tts))?;
                    talk.events.push(EngineEvent::AgentText {
                        turn_id: self.turn,
                        text: delta,
                    });
                }
                _ => {
                    self.flushed = true;
                    self.tts_input = None;
                }
            }
        }
        Ok(())
    }

    fn resample(&mut self, frame: &AudioFrame) -> Result<(), TurnOutcome> {
        let rate = frame.sample_rate;
        let resampler = match &mut self.resampler {
            Some((first, resampler)) if *first == rate => resampler,
            Some((first, _)) => {
                let text = format!("its sample rate went from {first} to {rate} Hz");
                return Err(broken(EngineStage::Tts, &text));
            }
            empty => {
                let resampler = Resampler::new(rate, self.device_rate).map_err(audio_failed)?;
                &mut empty.insert((rate, resampler)).1
            }
        };
        let samples = resampler.process(&frame.samples).map_err(audio_failed)?;
        self.spoken += frame.samples.len() as u64;
        self.unplayed.extend(samples);
        Ok(())
    }

    fn send_audio(&mut self) {
        let taken = self.playback.push(&self.unplayed);
        self.unplayed.drain(..taken);
        self.queued += taken as u64;
    }

    /// Notes how far playback has come.
    pub(crate) fn follow_playback(
        &mut self,
        talk: &mut Talk,
        now: Instant,
    ) -> Result<(), TurnOutcome> {
        let played = self.playback.played_frames() - self.base;
        if played == self.played {
            // More audio may have come in time for the device, so it is silent only from here on.
            if self.is_drained()
                && let Some(since) = self.playing_since.take()
            {
                self.heard.push(since..self.playback_since);
            }
            return Ok(());
        }
        self.played = played;
        self.playback_since = now;
        self.playing_since.get_or_insert(now);
        talk.mark(self.turn, Mark::FirstSpeakerSample, now);
        if let Some((rate, _)) = &self.resampler {
            // The resampler keeps back the last samples, under a millisecond, until more audio or
            // the end comes. They are no reason to leave out a phrase that has otherwise played.
            let heard = if self.unplayed.is_empty() && played == self.queued {
                PlayedUpTo(self.spoken)
            } else {
                PlayedUpTo::from_device_frames(played, self.device_rate, *rate)
                    .map_err(failed(EngineStage::Playback))?
            };
            talk.conversation.played_up_to(self.turn, heard);
        }
        Ok(())
    }
}

/// Audio the resampler refuses came from the text-to-speech stage.
fn audio_failed(error: voco_audio::AudioError) -> TurnOutcome {
    broken(
        EngineStage::Tts,
        &format!("its audio is unusable: {error:?}"),
    )
}
