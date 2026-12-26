use std::path::Path;
use std::sync::Arc;

use futures::stream::BoxStream;
use voco_core::{AudioFrame, CancelToken, Capabilities, Error, EventStream, Stt, SttEvent};

use crate::network::{Network, Wenet};
use crate::tokens::Tokens;
use crate::{Fbank, WenetOptions, run};

/// A streaming English speech-to-text stage. Its runs share one loaded model.
///
/// A run transcribes one utterance: the audio stream has to end where the speech does. No silence
/// is needed after the last word, because the run adds its own. Until the end it sends a
/// [`SttEvent::Partial`] after each 640 ms of audio that adds text, with all of the text so far;
/// then it sends exactly one [`SttEvent::Final`], with empty text if it heard no
/// words, and ends. The text is in lower case and without punctuation, and it only ever grows, so
/// there is no [`SttEvent::Revision`]. The stage does not judge when speech starts, stops or ends
/// a turn. The `start_ms` and `end_ms` of the final are when the model gave its first and its last
/// piece of text, not when the sound was heard: the start is mostly 0.2 to 0.6 s late. Neither is
/// later than the end of the audio, so for a short word at the very end they can be equal. The
/// events carry [`TurnId(0)`](voco_core::TurnId), since a run is not told its turn.
///
/// Audio at another rate than 16 kHz is resampled; a rate that changes within a run is
/// [`Error::Unsupported`]. Each run computes on a thread of its own, so a poll never blocks.
/// Once the cancel token is set or the stream is dropped, nothing more is sent and the thread
/// stops after the chunk it is computing.
pub struct WenetStt {
    network: Arc<dyn Network>,
    tokens: Arc<Tokens>,
}

impl WenetStt {
    /// Loads the model from the directory `dir`, which must hold the
    /// [files](crate::WenetModel::files) of `options.model`. This takes a moment and reads
    /// nothing from the network.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Backend`] if a file is missing or is not the pinned one. The text then
    /// names the file, where to get it and its checksum.
    pub fn load(dir: impl AsRef<Path>, options: WenetOptions) -> Result<Self, Error> {
        let (onnx, tokens) = options.model.read(dir.as_ref())?;
        Ok(Self {
            network: Arc::new(Wenet::load(onnx, options.threads)?),
            tokens: Arc::new(Tokens::parse(&tokens)?),
        })
    }
}

impl Stt for WenetStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(vec![Fbank::SAMPLE_RATE])
    }

    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        run::start(
            Arc::clone(&self.network),
            Arc::clone(&self.tokens),
            audio,
            cancel,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunker::Chunk;
    use crate::network::Memory;

    struct NoNetwork;

    impl Network for NoNetwork {
        fn score(&self, _: &Chunk, _: &mut Memory) -> Result<Vec<usize>, Error> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn the_stage_takes_audio_at_16_khz_and_gives_text() {
        let stt = WenetStt {
            network: Arc::new(NoNetwork),
            tokens: Arc::new(Tokens::parse("<blank> 0\n").expect("table")),
        };
        let expected = Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(vec![16_000]);
        assert_eq!(stt.capabilities(), expected);
    }
}
