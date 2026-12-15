use std::sync::{Arc, Mutex};

use crate::AudioError;
use crate::ring::{Ring, lock};

#[derive(Debug)]
struct State {
    ring: Ring,
    played: u64,
    underruns: u64,
    paused: bool,
    fed: bool,
    starving: bool,
}

#[derive(Clone, Debug)]
pub struct PlaybackBuffer {
    state: Arc<Mutex<State>>,
}

impl PlaybackBuffer {
    pub fn new(capacity_frames: usize) -> Result<Self, AudioError> {
        if capacity_frames == 0 {
            return Err(AudioError::InvalidConfig(
                "playback capacity must be at least one frame".into(),
            ));
        }
        Ok(Self {
            state: Arc::new(Mutex::new(State {
                ring: Ring::new(capacity_frames),
                played: 0,
                underruns: 0,
                paused: false,
                fed: false,
                starving: false,
            })),
        })
    }

    pub fn push(&self, samples: &[f32]) -> usize {
        let mut state = lock(&self.state);
        let accepted = state.ring.push(samples);
        if accepted > 0 {
            state.fed = true;
        }
        accepted
    }

    pub fn free(&self) -> usize {
        let state = lock(&self.state);
        state.ring.capacity() - state.ring.len()
    }

    pub fn len(&self) -> usize {
        lock(&self.state).ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> usize {
        lock(&self.state).ring.capacity()
    }

    pub fn render(&self, out: &mut [f32]) -> usize {
        let taken = self.render_audible(out);
        out[taken..].fill(0.0);
        taken
    }

    pub(crate) fn render_audible(&self, out: &mut [f32]) -> usize {
        if out.is_empty() {
            return 0;
        }
        let mut state = lock(&self.state);
        if state.paused {
            return 0;
        }
        let taken = state.ring.pop(out);
        state.played += taken as u64;
        if taken == out.len() {
            state.starving = false;
        } else if state.fed && !state.starving {
            state.underruns += 1;
            state.starving = true;
        }
        taken
    }

    pub fn played_frames(&self) -> u64 {
        lock(&self.state).played
    }

    pub fn underruns(&self) -> u64 {
        lock(&self.state).underruns
    }

    pub fn pause(&self) {
        lock(&self.state).paused = true;
    }

    pub fn resume(&self) {
        lock(&self.state).paused = false;
    }

    pub fn is_paused(&self) -> bool {
        lock(&self.state).paused
    }

    pub fn flush(&self) -> usize {
        let mut state = lock(&self.state);
        state.fed = false;
        state.starving = false;
        state.ring.clear()
    }
}
