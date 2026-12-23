use std::sync::Arc;

use futures::StreamExt;
use futures::stream::BoxStream;
use voco_core::{CancelToken, Capabilities, Event, EventStream, Tts, TtsInput, TtsOutput};

use crate::engine::{Engine, SAMPLE_RATE};
use crate::run::Run;

/// An English text-to-speech stage.
///
/// Each [`TtsInput::Text`] is spoken on its own, so send whole phrases or sentences, not single
/// words. Text without a letter or digit, such as an emoji, makes no sound. The stage has no
/// times for words: the last 10 ms of a phrase carry its text range and the audio before them
/// an empty one, so a phrase counts as heard once all of it has played.
///
/// A run computes on a thread of its own and at most a few frames ahead of its caller. The
/// cancel token, a [`TtsInput::Cancel`] for any turn and dropping the stream all end the run at
/// once. The model itself stops a little later, on the run's thread, and a new run does not
/// wait for it.
pub struct PhononTts {
    engine: Arc<dyn Engine>,
}

impl PhononTts {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called once a model can be opened")
    )]
    pub(crate) fn with_engine(engine: impl Engine + 'static) -> Self {
        Self {
            engine: Arc::new(engine),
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
        Run::new(Arc::clone(&self.engine), input, cancel).boxed()
    }
}
