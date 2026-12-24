use std::collections::VecDeque;

use voco_aec::{Aec, AecError, Reframer};
use voco_audio::{AudioEngine, CAPTURE_SAMPLE_RATE};
use voco_core::Error;

/// Why captured audio is missing. Everything captured before the gap and not yet listened to is
/// gone too.
pub(crate) enum Gap {
    /// A queue between the device and the engine was full. This many captured samples are gone.
    Lost(u64),
    /// The echo canceller refused a frame.
    Refused {
        error: Error,
        /// It has cleaned nothing since it last refused one in this run.
        repeated: bool,
    },
}

/// An echo canceller and what it needs to be fed.
pub(crate) struct Echo<A: Aec> {
    aec: A,
    far_end: Reframer,
    captured: Reframer,
}

impl<A: Aec> Echo<A> {
    pub(crate) fn new(aec: A) -> Result<Self, Error> {
        if aec.sample_rate() != CAPTURE_SAMPLE_RATE {
            return Err(Error::Unsupported(format!(
                "the echo canceller takes {} Hz, the capture is {CAPTURE_SAMPLE_RATE} Hz",
                aec.sample_rate()
            )));
        }
        let reframer = Reframer::new(aec.frame_len());
        let reframer = reframer.map_err(|e| Error::Unsupported(e.to_string()))?;
        Ok(Self {
            aec,
            far_end: reframer.clone(),
            captured: reframer,
        })
    }

    fn reset(&mut self) {
        self.aec.reset();
        self.far_end.reset();
        self.captured.reset();
    }

    /// Adds `captured` without the echo of `far_end` to `cleaned`.
    fn clean(
        &mut self,
        far_end: &[f32],
        captured: &[f32],
        cleaned: &mut VecDeque<f32>,
    ) -> Result<(), AecError> {
        let mut played = VecDeque::new();
        self.far_end.push(far_end, |frame| {
            played.push_back(frame.to_vec());
            Ok(())
        })?;
        // One frame of each side in turn, however many have come: a canceller given many frames
        // of one side in a row may lose track of the delay between the two. Both end now, so the
        // far end's surplus is the oldest.
        let mut out = vec![0.0; self.captured.frame_len()];
        let frames = (self.captured.pending() + captured.len()) / out.len();
        for frame in played.drain(..played.len().saturating_sub(frames)) {
            self.aec.push_far_end(&frame)?;
        }
        self.captured.push(captured, |frame| {
            if let Some(played) = played.pop_front() {
                self.aec.push_far_end(&played)?;
            }
            self.aec.process(frame, &mut out)?;
            cleaned.extend(&out);
            Ok(())
        })?;
        Ok(())
    }
}

/// The captured audio on its way from the device to the session, through the echo canceller if
/// there is one.
pub(crate) struct Microphone<'a, A: Aec> {
    audio: &'a mut AudioEngine,
    echo: Option<&'a mut Echo<A>>,
    /// Audio to listen to.
    ready: VecDeque<f32>,
    /// The echo canceller has cleaned nothing since it last refused a frame.
    failing: bool,
    /// What [`Microphone::dropped`] returned when it was last looked at.
    dropped: [u64; 2],
}

impl<'a, A: Aec> Microphone<'a, A> {
    /// Listens from now on. Older audio is thrown away.
    pub(crate) fn open(audio: &'a mut AudioEngine, echo: Option<&'a mut Echo<A>>) -> Self {
        let mut microphone = Self {
            audio,
            echo,
            ready: VecDeque::new(),
            failing: false,
            dropped: [0; 2],
        };
        microphone.restart();
        microphone
    }

    /// Takes in what was captured since the last call and returns how many samples that was.
    pub(crate) fn read(&mut self) -> Result<usize, Gap> {
        let captured = read_all(|chunk| self.audio.read_capture(chunk));
        // The far end comes second, so that it has everything that can be heard in the capture.
        let far_end = match self.echo {
            Some(_) => read_all(|chunk| self.audio.read_far_end(chunk)),
            None => Vec::new(),
        };
        if self.dropped() != self.dropped {
            // A gap in the far end alone may come when nothing was captured.
            return match captured.len() as u64 + self.restart() {
                0 => Ok(0),
                lost => Err(Gap::Lost(lost)),
            };
        }
        let Some(echo) = &mut self.echo else {
            self.ready.extend(&captured);
            return Ok(captured.len());
        };
        let waiting = self.ready.len();
        let result = echo.clean(&far_end, &captured, &mut self.ready);
        self.failing &= self.ready.len() == waiting;
        if let Err(error) = result {
            let repeated = std::mem::replace(&mut self.failing, true);
            self.restart();
            return Err(Gap::Refused {
                error: Error::Backend(error.to_string()),
                repeated,
            });
        }
        Ok(captured.len())
    }

    /// Takes the next `len` samples to listen to, if there are that many.
    pub(crate) fn frame(&mut self, len: usize) -> Option<Vec<f32>> {
        (self.ready.len() >= len).then(|| self.ready.drain(..len).collect())
    }

    /// How many times [`Microphone::frame`] can be called before the next read.
    pub(crate) fn waiting(&self, len: usize) -> usize {
        self.ready.len() / len
    }

    /// Forgets what was read and not listened to.
    pub(crate) fn clear(&mut self) {
        self.ready.clear();
    }

    /// Throws away all audio up to now and resets the echo canceller, which needs both sides
    /// whole and in step. Returns how many captured samples are lost, except those that were
    /// read but not made ready.
    fn restart(&mut self) -> u64 {
        let mut lost = self.ready.len();
        self.clear();
        if let Some(echo) = &mut self.echo {
            // The far end goes first, so that as little as possible is captured from here on whose
            // far end is thrown away.
            read_all(|chunk| self.audio.read_far_end(chunk));
            lost += echo.captured.pending();
            echo.reset();
        }
        lost += read_all(|chunk| self.audio.read_capture(chunk)).len();
        let dropped = self.dropped();
        let refused = dropped[0] - self.dropped[0];
        self.dropped = dropped;
        lost as u64 + refused
    }

    /// How many samples the full queues have refused so far: captured ones and, if anyone reads
    /// it, those of the far end.
    fn dropped(&self) -> [u64; 2] {
        let far_end = match self.echo {
            Some(_) => self.audio.far_end_dropped(),
            None => 0,
        };
        [self.audio.capture_dropped(), far_end]
    }
}

/// Empties a queue.
fn read_all(mut read: impl FnMut(&mut [f32]) -> usize) -> Vec<f32> {
    let mut samples = Vec::new();
    let mut chunk = [0.0; 1600];
    loop {
        match read(&mut chunk) {
            0 => return samples,
            count => samples.extend_from_slice(&chunk[..count]),
        }
    }
}
