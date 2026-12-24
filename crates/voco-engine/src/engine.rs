use std::sync::Arc;

use voco_aec::PassthroughAec;
use voco_audio::AudioEngine;
use voco_core::{CancelToken, Error, History, Mid, Stt, Tts};
use voco_vad::Vad;

use crate::parts::Parts;
use crate::session::Session;
use crate::{EngineEvent, EngineOptions};

/// Holds a spoken conversation in which one side speaks at a time.
///
/// While the user speaks, their audio goes to the speech-to-text stage. When their turn is
/// over, the transcript goes to the middle, its reply is cut into phrases for the
/// text-to-speech stage, and the audio is played. The microphone is ignored from the end of the
/// user's turn until the reply has played: the user cannot interrupt.
///
/// The middle gets the transcript to answer, and before it what was said in earlier turns, if
/// anything, as [`MidInput::History`](voco_core::MidInput::History). A reply that failed or was
/// cut short is in there only as far as the user heard it. Nothing limits the history's length.
pub struct HalfDuplexEngine<V: Vad> {
    parts: Parts<V>,
}

impl<V: Vad> HalfDuplexEngine<V> {
    /// Creates an engine over the three stages and a voice activity detector.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] unless `stt` turns audio into text, `mid` text into text
    /// and `tts` text into audio; if `vad`, or `stt` when it lists its rates, does not take
    /// [`CAPTURE_SAMPLE_RATE`](voco_audio::CAPTURE_SAMPLE_RATE); or if a setting is refused: a
    /// limit of zero, or a value that [`Endpointer::new`](voco_vad::Endpointer::new) or
    /// [`TurnEndDetector::new`](voco_vad::TurnEndDetector::new) rejects.
    pub fn new(
        stt: Arc<dyn Stt>,
        mid: Arc<dyn Mid>,
        tts: Arc<dyn Tts>,
        vad: V,
        options: EngineOptions,
    ) -> Result<Self, Error> {
        Ok(Self {
            parts: Parts::new(stt, mid, tts, vad, options)?,
        })
    }

    /// Holds a conversation on `audio` until `stop` is cancelled, and returns what was said.
    ///
    /// It must run on a tokio runtime with time enabled. Audio captured before the call is
    /// ignored. A turn that fails is reported in [`EngineEvent::TurnEnded`] and the engine
    /// listens on. The history has the agent's replies as far as they were heard. It starts empty
    /// in each call. Turn ids rise from 0 in each call; a reply that was cut short uses up two,
    /// unless what interrupted it goes on as the next turn.
    ///
    /// `stop` is noticed within 10 ms. Then, and also when the future is dropped, every
    /// stage's token is cancelled, its stream is dropped and queued audio is flushed. The
    /// engine starts no task of its own, and nothing else may use the playback buffer while it
    /// runs.
    ///
    /// `on_event` is called from the task that runs the audio, so it must not block.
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
        Session::<V, PassthroughAec>::new(&mut self.parts, audio, None)
            .run(stop, on_event)
            .await
    }
}
