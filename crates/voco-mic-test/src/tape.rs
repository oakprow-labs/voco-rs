use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use voco_audio::InputCallback;

/// The sound since the last [`Tape::take`], in memory only.
#[derive(Clone)]
pub(crate) struct Tape {
    held: Arc<Mutex<Vec<f32>>>,
    longest: usize,
}

impl Tape {
    /// A tape that keeps the first `longest` samples after each take and drops the rest.
    pub(crate) fn new(longest: usize) -> Self {
        Self {
            held: Arc::new(Mutex::new(Vec::with_capacity(longest))),
            longest,
        }
    }

    /// What a microphone calls with its samples. The memory is there already, so it never waits
    /// for more on the sound system's thread.
    pub(crate) fn sink(&self) -> InputCallback {
        let tape = self.clone();
        Box::new(move |samples| {
            let mut held = tape.lock();
            let room = tape.longest - held.len();
            held.extend_from_slice(&samples[..samples.len().min(room)]);
        })
    }

    pub(crate) fn take(&self) -> Vec<f32> {
        let empty = Vec::with_capacity(self.longest);
        std::mem::replace(&mut *self.lock(), empty)
    }

    fn lock(&self) -> MutexGuard<'_, Vec<f32>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
