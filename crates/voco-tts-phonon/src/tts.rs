use std::path::Path;
use std::sync::Arc;

use futures::StreamExt;
use futures::stream::BoxStream;
use voco_core::{CancelToken, Capabilities, Error, Event, EventStream, Tts, TtsInput, TtsOutput};

use crate::PhononOptions;
use crate::engine::{Engine, SAMPLE_RATE};
use crate::files::{self, MODEL_FILES};
use crate::model::Model;
use crate::run::Run;
use crate::speeches::Speeches;

/// An English text-to-speech stage.
///
/// Each [`TtsInput::Text`] is spoken on its own, so send whole phrases or sentences, not single
/// words. Text without a letter or digit, such as an emoji, makes no sound. The stage has no
/// times for words: the last 10 ms of a phrase carry its text range and the audio before them
/// an empty one, so a phrase counts as heard once all of it has played. Silent text counts as
/// heard with the next phrase, so at the very end of a turn it never does.
///
/// A run computes on a thread of its own, which pauses when the caller falls behind. The
/// cancel token, a [`TtsInput::Cancel`] for any turn and dropping the stream all end the run at
/// once. Only a [`TtsInput::Cancel`] sent while 64 KiB or more of text waits to be spoken is not
/// read until less is waiting. The model itself stops a little later, on the run's thread; a new
/// run does not wait for it unless three or more cancelled ones are still stopping.
pub struct PhononTts {
    engine: Arc<dyn Engine>,
    speeches: Arc<Speeches>,
}

impl PhononTts {
    /// Loads the model from `dir`, which must hold the four files of the pinned revision; the
    /// [crate documentation](crate) says where to get them. Other files in it are ignored.
    ///
    /// This takes a while: it hashes about 65 MB, loads the model and speaks a word to nobody,
    /// so that the first reply is as quick as the others.
    ///
    /// # Errors
    ///
    /// [`Error::Unsupported`] if an option is out of its range. [`Error::Backend`] if a file is
    /// missing or is not the pinned one, which names each such file with its address and its
    /// SHA-256, or if the model cannot be loaded.
    pub fn open(dir: impl AsRef<Path>, options: PhononOptions) -> Result<Self, Error> {
        options.check()?;
        let dir = dir.as_ref();
        files::check(dir, &MODEL_FILES)?;
        Ok(Self::with_engine(Model::load(dir, &options)?))
    }

    pub(crate) fn with_engine(engine: impl Engine + 'static) -> Self {
        Self {
            engine: Arc::new(engine),
            speeches: Arc::default(),
        }
    }
}

impl Tts for PhononTts {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_text(true)
            .emits_audio(true)
            .sample_rates(vec![SAMPLE_RATE])
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        let (engine, speeches) = (Arc::clone(&self.engine), Arc::clone(&self.speeches));
        Run::new(engine, speeches, input, cancel).boxed()
    }
}
