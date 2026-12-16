use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::AudioError;
use crate::ring::Ring;

#[derive(Debug)]
struct State {
    ring: Ring,
    producers: Mutex<()>,
    played: AtomicU64,
    underruns: AtomicU64,
    paused: AtomicBool,
    fed: AtomicBool,
    starving: AtomicBool,
}

/// Audio waiting to be played, and a count of the frames actually handed to the speaker.
///
/// A cheap-to-clone handle: every clone shares one buffer, and every method takes `&self`. One side pushes samples, the output callback renders them, and any side may pause, resume or flush. None of them blocks for long or allocates after creation. The played-frame counter excludes silence padding and frames dropped by a flush, and never goes down, so it says how much of the pushed audio was heard.
#[derive(Clone, Debug)]
pub struct PlaybackBuffer {
    state: Arc<State>,
}

impl PlaybackBuffer {
    /// Creates a buffer holding up to `capacity_frames` samples. Fails with [`AudioError::InvalidConfig`] when the capacity is 0.
    pub fn new(capacity_frames: usize) -> Result<Self, AudioError> {
        if capacity_frames == 0 {
            return Err(AudioError::InvalidConfig(
                "playback capacity must be at least one frame".into(),
            ));
        }
        Ok(Self {
            state: Arc::new(State {
                ring: Ring::new(capacity_frames),
                producers: Mutex::new(()),
                played: AtomicU64::new(0),
                underruns: AtomicU64::new(0),
                paused: AtomicBool::new(false),
                fed: AtomicBool::new(false),
                starving: AtomicBool::new(false),
            }),
        })
    }

    /// Appends as many of `samples` as fit and returns how many were accepted. It never blocks on a full buffer: the caller keeps the rest.
    pub fn push(&self, samples: &[f32]) -> usize {
        let _producer = self
            .state
            .producers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let accepted = self.state.ring.push(samples);
        if accepted > 0 {
            self.state.fed.store(true, Ordering::Release);
        }
        accepted
    }

    /// Returns how many samples can still be pushed.
    pub fn free(&self) -> usize {
        self.state.ring.capacity() - self.state.ring.len()
    }

    /// Returns how many samples are queued and not yet played or flushed.
    pub fn len(&self) -> usize {
        self.state.ring.len()
    }

    /// Returns whether no samples are queued.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the most samples the buffer can hold.
    pub fn capacity(&self) -> usize {
        self.state.ring.capacity()
    }

    /// Fills `out` from the queue and returns how many samples came from the buffer; the rest of `out` is set to silence. It returns 0 and writes silence while the buffer is paused. Samples taken here count as played. A call that takes fewer samples than asked, while not paused and after audio was pushed since the last flush, counts one underrun; further short calls add none until a full one ends the episode.
    pub fn render(&self, out: &mut [f32]) -> usize {
        let taken = self.render_audible(out);
        out[taken..].fill(0.0);
        taken
    }

    pub(crate) fn render_audible(&self, out: &mut [f32]) -> usize {
        let state = &*self.state;
        if out.is_empty() || state.paused.load(Ordering::Acquire) {
            return 0;
        }
        let taken = state.ring.pop(out);
        state.played.fetch_add(taken as u64, Ordering::AcqRel);
        if taken == out.len() {
            state.starving.store(false, Ordering::Release);
        } else if state.fed.load(Ordering::Acquire) && !state.starving.swap(true, Ordering::AcqRel)
        {
            state.underruns.fetch_add(1, Ordering::AcqRel);
        }
        taken
    }

    /// Returns the number of frames handed to the speaker so far, excluding padding. A flush keeps the value and later frames continue from it.
    pub fn played_frames(&self) -> u64 {
        self.state.played.load(Ordering::Acquire)
    }

    /// Returns the number of underrun episodes so far.
    pub fn underruns(&self) -> u64 {
        self.state.underruns.load(Ordering::Acquire)
    }

    /// Pauses output: [`render`](PlaybackBuffer::render) returns silence and the played count stands still. Queued samples stay queued.
    pub fn pause(&self) {
        self.state.paused.store(true, Ordering::Release);
    }

    /// Resumes output after a [`pause`](PlaybackBuffer::pause).
    pub fn resume(&self) {
        self.state.paused.store(false, Ordering::Release);
    }

    /// Returns whether the buffer is paused.
    pub fn is_paused(&self) -> bool {
        self.state.paused.load(Ordering::Acquire)
    }

    /// Drops every queued sample, leaving the paused state as it was, and returns how many were dropped. The dropped frames are not counted as played, and the buffer counts as idle, not underrun, until it is fed again.
    pub fn flush(&self) -> usize {
        self.state.fed.store(false, Ordering::Release);
        self.state.starving.store(false, Ordering::Release);
        self.state.ring.clear()
    }
}
