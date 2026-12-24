use std::sync::Arc;

use voco_aec::Aec;
use voco_audio::AudioEngine;
use voco_core::{CancelToken, Error, History, Mid, Stt, Tts};
use voco_vad::Vad;

use crate::microphone::Echo;
use crate::parts::Parts;
use crate::session::Session;
use crate::{EngineEvent, EngineOptions};

/// Holds a spoken conversation and listens to the user while the agent speaks.
///
/// An echo canceller takes the agent's own voice out of what the microphone hears. It gets
/// everything the speaker plays, silence included, and everything the microphone captures, for as
/// long as the engine runs. Only what it returns goes to the voice activity detector and to the
/// speech-to-text stage. With headphones there is no echo, and
/// [`PassthroughAec`](voco_aec::PassthroughAec) leaves the capture as it is.
///
/// Without headphones, the speaker and the microphone should be one device, or share a clock.
/// Nothing here corrects for two clocks that drift apart: the canceller then leaves some of the
/// agent's voice in, and the agent may pause or cut off its own reply.
///
/// # A sound over the reply
///
/// The reply pauses as soon as the endpointer has confirmed a sound, and the speech-to-text
/// stage gets the sound in a run of its own. [`EngineOptions::overlap`] says what counts as what,
/// and [`EngineEvent::Overlap`] tells the result:
///
/// - After noise, and after a backchannel such as "mm-hm", the reply goes on where it stopped.
/// - An interruption ends the turn with [`TurnOutcome::Interrupted`](crate::TurnOutcome). The
///   history keeps the phrases of the reply that were heard to their end. What the user has said
///   and what follows is the next turn, which begins at once.
///
/// The end of a sound closes the audio of its run, and the words of a short one such as "stop"
/// mostly come only then. It is a turn like any other all the same: it is over once the silence,
/// from the end of the word on, has lasted as long as the
/// [`TurnEndDetector`](voco_vad::TurnEndDetector) asks. That may be so by the time the words are
/// there. If the user goes on before the turn is over, a second run hears that, and the turn has
/// the words of both. What they add before it is known that they have interrupted is part of the
/// turn too, however long the silence was.
///
/// A sound is listened to for as long as the minimum speech and the resume timeout of
/// [`OverlapConfig`](voco_core::OverlapConfig) together, from the pause of the reply on: 2.5 s by
/// default. If it still goes on then and has no words yet, it is noise at once. If it has words,
/// or if it has just gone silent and the endpointer has not reported its end yet, the
/// speech-to-text stage has [`EngineOptions::overlap_stt_limit`] from then on to finish. What is
/// left of the sound is ignored until there is a pause in it. If it turns out to be an
/// interruption, a second run hears what is left of it.
///
/// If the endpointer reports the end of a sound before that, its words are waited for until the
/// speech-to-text stage has finished, but not for longer than this:
///
/// - A short sound, which has lasted for less than the minimum speech from the pause on (500 ms
///   by default), and any sound that has words: [`EngineOptions::overlap_stt_limit`].
/// - A longer sound with no words yet: until 2.5 s after the pause, as above, or until that limit
///   has passed if this is later.
///
/// With the default settings, a sound holds the reply for 3 s at most.
///
/// If the middle or the voice fails or times out before it is known what a sound is, the reply is
/// over and the sound is the next turn, whether the user has finished or not. A cough then makes a
/// turn that ends with [`TurnOutcome::NoSpeech`](crate::TurnOutcome).
///
/// Speech that starts before the reply is over but is confirmed only once all of it has played
/// is the next turn. There is no [`EngineOptions::listen_delay`].
///
/// Speech that comes while the transcript of the user's turn is still on the way waits for it. It
/// is then a sound over the reply, or the next turn if there is no reply. Its words count as soon
/// as they are there, and the speech-to-text stage has as much time to find them as if the user
/// spoke from the pause of the reply on.
pub struct FullDuplexEngine<V: Vad, A: Aec> {
    parts: Parts<V>,
    echo: Echo<A>,
}

impl<V: Vad, A: Aec> FullDuplexEngine<V, A> {
    /// Creates an engine over the three stages, a voice activity detector and an echo canceller.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] if `aec` does not take
    /// [`CAPTURE_SAMPLE_RATE`](voco_audio::CAPTURE_SAMPLE_RATE), or frames of a length that
    /// [`Reframer::new`](voco_aec::Reframer::new) accepts, and for everything that
    /// [`HalfDuplexEngine::new`](crate::HalfDuplexEngine::new) refuses.
    pub fn new(
        stt: Arc<dyn Stt>,
        mid: Arc<dyn Mid>,
        tts: Arc<dyn Tts>,
        vad: V,
        aec: A,
        options: EngineOptions,
    ) -> Result<Self, Error> {
        Ok(Self {
            parts: Parts::new(stt, mid, tts, vad, options)?,
            echo: Echo::new(aec)?,
        })
    }

    /// Holds a conversation on `audio` until `stop` is cancelled, and returns what was said.
    ///
    /// What [`HalfDuplexEngine::run`](crate::HalfDuplexEngine::run) says holds here too. The
    /// engine also reads the far end of `audio`, which nothing else may read while it runs, and
    /// runs the canceller on the calling task.
    ///
    /// Each call resets the canceller. So does a gap on either side, because the canceller needs
    /// both without gaps: lost audio, and a frame the canceller refuses. Turns do not. The queued
    /// audio of both sides is dropped at a gap, and a canceller that has to adapt lets some echo
    /// through until it has.
    ///
    /// # Errors
    ///
    /// Returns an error only if the engine's own turn state is broken.
    pub async fn run(
        &mut self,
        audio: &mut AudioEngine,
        stop: &CancelToken,
        on_event: impl FnMut(EngineEvent),
    ) -> Result<History, Error> {
        Session::new(&mut self.parts, audio, Some(&mut self.echo))
            .run(stop, on_event)
            .await
    }
}
