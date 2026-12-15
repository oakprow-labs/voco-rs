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

#[derive(Clone, Debug)]
pub struct PlaybackBuffer {
    state: Arc<State>,
}

impl PlaybackBuffer {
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

    pub fn free(&self) -> usize {
        self.state.ring.capacity() - self.state.ring.len()
    }

    pub fn len(&self) -> usize {
        self.state.ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> usize {
        self.state.ring.capacity()
    }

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

    pub fn played_frames(&self) -> u64 {
        self.state.played.load(Ordering::Acquire)
    }

    pub fn underruns(&self) -> u64 {
        self.state.underruns.load(Ordering::Acquire)
    }

    pub fn pause(&self) {
        self.state.paused.store(true, Ordering::Release);
    }

    pub fn resume(&self) {
        self.state.paused.store(false, Ordering::Release);
    }

    pub fn is_paused(&self) -> bool {
        self.state.paused.load(Ordering::Acquire)
    }

    pub fn flush(&self) -> usize {
        self.state.fed.store(false, Ordering::Release);
        self.state.starving.store(false, Ordering::Release);
        self.state.ring.clear()
    }
}
