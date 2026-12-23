use std::sync::Arc;

use voco_audio::{AudioEngine, CAPTURE_SAMPLE_RATE};
use voco_core::{CancelToken, Capabilities, Error, History, Stt};
use voco_vad::{Endpointer, TurnEndDetector, Vad};

use crate::session::Session;
use crate::{EngineEvent, EngineOptions};

/// Listens to a user who speaks in turns, and transcribes each turn.
///
/// While the user speaks, their audio goes to the speech-to-text stage. The microphone is
/// ignored from the end of their turn until the transcript is there.
pub struct HalfDuplexEngine<V: Vad> {
    pub(crate) stt: Arc<dyn Stt>,
    pub(crate) endpointer: Endpointer<V>,
    pub(crate) detector: TurnEndDetector,
    pub(crate) frame_len: usize,
    pub(crate) options: EngineOptions,
}

impl<V: Vad> HalfDuplexEngine<V> {
    /// Creates an engine over a speech-to-text stage and a voice activity detector.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] unless `stt` turns audio into text; if `vad`, or `stt`
    /// when it lists its rates, does not take [`CAPTURE_SAMPLE_RATE`]; or if a setting is
    /// refused: a limit of zero, or a value that [`Endpointer::new`] or
    /// [`TurnEndDetector::new`] rejects.
    pub fn new(stt: Arc<dyn Stt>, vad: V, options: EngineOptions) -> Result<Self, Error> {
        check(&stt.capabilities())?;
        if vad.sample_rate() != CAPTURE_SAMPLE_RATE {
            return Err(Error::Unsupported(format!(
                "the voice activity detector takes {} Hz, the capture is {CAPTURE_SAMPLE_RATE} Hz",
                vad.sample_rate()
            )));
        }
        options.validate()?;
        let frame_len = vad.frame_len();
        let endpointer = Endpointer::new(vad, options.endpointer.clone())
            .map_err(|e| Error::Unsupported(e.to_string()))?;
        let detector = TurnEndDetector::new(options.hold.clone())
            .map_err(|e| Error::Unsupported(e.to_string()))?;
        Ok(Self {
            stt,
            endpointer,
            detector,
            frame_len,
            options,
        })
    }

    /// Listens on `audio` until `stop` is cancelled, and returns what was said.
    ///
    /// It must run on a tokio runtime with time enabled. Audio captured before the call is
    /// ignored. A turn that fails is reported in [`EngineEvent::TurnEnded`] and the engine
    /// listens on. Turn ids rise from 0 in each call.
    ///
    /// `stop` is noticed within 10 ms. Then, and also when the future is dropped, the stage's
    /// token is cancelled and its stream is dropped. The engine starts no task of its own.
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
        Session::new(self, audio).run(stop, on_event).await
    }
}

fn check(stt: &Capabilities) -> Result<(), Error> {
    let refuse = |text: &str| Err(Error::Unsupported(text.into()));
    if !(stt.takes_audio && stt.emits_text) {
        return refuse("the speech-to-text stage must take audio and emit text");
    }
    if !stt.sample_rates.is_empty() && !stt.sample_rates.contains(&CAPTURE_SAMPLE_RATE) {
        return refuse("the speech-to-text stage does not take the capture rate");
    }
    Ok(())
}
