use std::sync::Arc;

use voco_audio::{AudioEngine, CAPTURE_SAMPLE_RATE};
use voco_core::{CancelToken, Capabilities, Error, History, Mid, Stt, Tts};
use voco_vad::{Endpointer, TurnEndDetector, Vad};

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
    pub(crate) stt: Arc<dyn Stt>,
    pub(crate) mid: Arc<dyn Mid>,
    pub(crate) tts: Arc<dyn Tts>,
    pub(crate) endpointer: Endpointer<V>,
    pub(crate) detector: TurnEndDetector,
    pub(crate) frame_len: usize,
    pub(crate) options: EngineOptions,
}

impl<V: Vad> HalfDuplexEngine<V> {
    /// Creates an engine over the three stages and a voice activity detector.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] unless `stt` turns audio into text, `mid` text into text
    /// and `tts` text into audio; if `vad`, or `stt` when it lists its rates, does not take
    /// [`CAPTURE_SAMPLE_RATE`]; or if a setting is refused: a limit of zero, or a value that
    /// [`Endpointer::new`] or [`TurnEndDetector::new`] rejects.
    pub fn new(
        stt: Arc<dyn Stt>,
        mid: Arc<dyn Mid>,
        tts: Arc<dyn Tts>,
        vad: V,
        options: EngineOptions,
    ) -> Result<Self, Error> {
        check(
            &stt.capabilities(),
            &mid.capabilities(),
            &tts.capabilities(),
        )?;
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
            mid,
            tts,
            endpointer,
            detector,
            frame_len,
            options,
        })
    }

    /// Holds a conversation on `audio` until `stop` is cancelled, and returns what was said.
    ///
    /// It must run on a tokio runtime with time enabled. Audio captured before the call is
    /// ignored. A turn that fails is reported in [`EngineEvent::TurnEnded`] and the engine
    /// listens on. The history has the agent's replies as far as they were heard. It starts empty
    /// in each call. Turn ids rise from 0 in each call; a reply that was cut short uses up two.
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
        Session::new(self, audio).run(stop, on_event).await
    }
}

fn check(stt: &Capabilities, mid: &Capabilities, tts: &Capabilities) -> Result<(), Error> {
    let refuse = |text: &str| Err(Error::Unsupported(text.into()));
    if !(stt.takes_audio && stt.emits_text) {
        return refuse("the speech-to-text stage must take audio and emit text");
    }
    if !stt.sample_rates.is_empty() && !stt.sample_rates.contains(&CAPTURE_SAMPLE_RATE) {
        return refuse("the speech-to-text stage does not take the capture rate");
    }
    if !(mid.takes_text && mid.emits_text) || mid.takes_audio || mid.emits_audio {
        return refuse("the middle must be text in and text out");
    }
    if !(tts.takes_text && tts.emits_audio) {
        return refuse("the text-to-speech stage must take text and emit audio");
    }
    Ok(())
}
