use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use futures::stream::{self, BoxStream};
use voco_audio::{AudioError, Resampler};
use voco_core::{AudioFrame, CancelToken, Error, Event, EventStream, SttEvent, TurnId};

use crate::Fbank;
use crate::chunker::{Chunk, Chunker, STEP_SAMPLES};
use crate::ctc::Decoder;
use crate::network::{Memory, Network};
use crate::tokens::Tokens;

#[cfg(test)]
mod tests;

/// Events kept for a caller that does not read them; then the run waits.
const EVENTS_AHEAD: usize = 4;
/// How often a waiting run looks whether it is still wanted: a cancel token wakes nobody.
const CHECK: Duration = Duration::from_millis(10);
/// Samples taken from a frame at a time, so that a run also stops soon within a very long one.
const PIECE: usize = STEP_SAMPLES;
/// Length of a frame of the model's output.
const FRAME_MS: u64 = 40;

type Output = Result<Event<SttEvent>, Error>;

/// Transcribes the utterance in `audio` on a thread of its own.
pub(crate) fn start(
    network: Arc<dyn Network>,
    tokens: Arc<Tokens>,
    audio: BoxStream<'static, AudioFrame>,
    cancel: CancelToken,
) -> EventStream<SttEvent> {
    let (events, mut output) = mpsc::channel(EVENTS_AHEAD);
    let run = Run {
        network,
        tokens,
        memory: Memory::default(),
        decoder: Decoder::default(),
        audio,
        events,
        seq: 0,
        cancel: cancel.clone(),
    };
    let thread = thread::Builder::new().name("wenet".into());
    if let Err(e) = thread.spawn(move || run.run()) {
        let error = Error::Backend(format!("cannot start the speech-to-text thread: {e}"));
        return stream::iter([Err(error)]).boxed();
    }
    stream::poll_fn(move |cx| {
        if cancel.is_cancelled() {
            return Poll::Ready(None);
        }
        output.poll_next_unpin(cx)
    })
    .boxed()
}

struct Run {
    network: Arc<dyn Network>,
    tokens: Arc<Tokens>,
    memory: Memory,
    decoder: Decoder,
    audio: BoxStream<'static, AudioFrame>,
    events: mpsc::Sender<Output>,
    seq: u64,
    cancel: CancelToken,
}

/// In here [`Error::Cancelled`] means that nobody wants the rest of the run.
impl Run {
    fn run(mut self) {
        let ended = catch_unwind(AssertUnwindSafe(|| self.transcribe()))
            .unwrap_or_else(|_| Err(Error::Backend("the speech-to-text thread panicked".into())));
        match ended {
            Ok(()) | Err(Error::Cancelled) => {}
            Err(error) => _ = self.send(Err(error)),
        }
    }

    fn transcribe(&mut self) -> Result<(), Error> {
        let mut input = Input::default();
        let mut chunker = Chunker::default();
        while let Some(frame) = self.next_audio()? {
            input.expect_rate(frame.sample_rate)?;
            for piece in frame.samples.chunks(PIECE) {
                chunker.push(&input.resample(piece)?, |chunk| self.partial(chunk))?;
            }
        }
        chunker.push(&input.finish()?, |chunk| self.score(chunk))?;
        chunker.finish(|chunk| self.score(chunk))?;
        let heard = self.decoder.heard();
        let ms = |frame: u64| input.length_ms().min(frame * FRAME_MS);
        self.emit(SttEvent::Final {
            text: self.decoder.text().to_owned(),
            start_ms: ms(heard.start),
            end_ms: ms(heard.end),
        })
    }

    fn partial(&mut self, chunk: &Chunk) -> Result<(), Error> {
        let before = self.decoder.text().len();
        self.score(chunk)?;
        if self.decoder.text().len() == before {
            return Ok(());
        }
        self.emit(SttEvent::Partial {
            text: self.decoder.text().to_owned(),
            stable_prefix_len: self.decoder.stable_len(),
        })
    }

    fn score(&mut self, chunk: &Chunk) -> Result<(), Error> {
        if self.cancel.is_cancelled() || self.events.is_closed() {
            return Err(Error::Cancelled);
        }
        for id in self.network.score(chunk, &mut self.memory)? {
            self.decoder.push(id, &self.tokens)?;
        }
        Ok(())
    }

    fn next_audio(&mut self) -> Result<Option<AudioFrame>, Error> {
        wait(&self.cancel, |cx| {
            if self.events.is_closed() {
                return Poll::Ready(Err(Error::Cancelled));
            }
            self.audio.poll_next_unpin(cx).map(Ok)
        })
    }

    fn emit(&mut self, event: SttEvent) -> Result<(), Error> {
        let event = Event::new(TurnId(0), self.seq, event);
        self.seq += 1;
        self.send(Ok(event))
    }

    fn send(&mut self, output: Output) -> Result<(), Error> {
        let unwanted = |_| Error::Cancelled;
        wait(&self.cancel, |cx| {
            self.events.poll_ready(cx).map_err(unwanted)
        })?;
        self.events.start_send(output).map_err(unwanted)
    }
}

/// The audio of one utterance, brought to the rate of the features.
#[derive(Default)]
struct Input {
    resampler: Option<(u32, Resampler)>,
    /// Samples at the rate of the features.
    samples: u64,
}

impl Input {
    /// Prepares for audio at `rate`, which has to stay the same.
    fn expect_rate(&mut self, rate: u32) -> Result<(), Error> {
        match &self.resampler {
            Some((first, _)) if *first != rate => Err(Error::Unsupported(format!(
                "the audio changed from {first} Hz to {rate} Hz within an utterance"
            ))),
            Some(_) => Ok(()),
            None => {
                let new = Resampler::new(rate, Fbank::SAMPLE_RATE).map_err(refused)?;
                self.resampler = Some((rate, new));
                Ok(())
            }
        }
    }

    fn resample(&mut self, samples: &[f32]) -> Result<Vec<f32>, Error> {
        let Some((_, resampler)) = &mut self.resampler else {
            return Ok(Vec::new());
        };
        let samples = resampler.process(samples).map_err(refused)?;
        self.samples += samples.len() as u64;
        Ok(samples)
    }

    fn finish(&mut self) -> Result<Vec<f32>, Error> {
        let Some((_, resampler)) = &mut self.resampler else {
            return Ok(Vec::new());
        };
        let samples = resampler.finish().map_err(refused)?;
        self.samples += samples.len() as u64;
        Ok(samples)
    }

    fn length_ms(&self) -> u64 {
        self.samples * 1_000 / u64::from(Fbank::SAMPLE_RATE)
    }
}

fn refused(error: AudioError) -> Error {
    Error::Unsupported(format!("the audio cannot be resampled: {error:?}"))
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Blocks this thread until `poll` is ready or `cancel` is set.
fn wait<T>(
    cancel: &CancelToken,
    mut poll: impl FnMut(&mut Context<'_>) -> Poll<Result<T, Error>>,
) -> Result<T, Error> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if let Poll::Ready(result) = poll(&mut cx) {
            return result;
        }
        thread::park_timeout(CHECK);
    }
}
