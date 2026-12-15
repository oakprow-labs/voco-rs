use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub(crate) struct Ring {
    storage: Vec<f32>,
    head: usize,
    len: usize,
}

impl Ring {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            storage: vec![0.0; capacity],
            head: 0,
            len: 0,
        }
    }

    pub(crate) fn capacity(&self) -> usize {
        self.storage.len()
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn push(&mut self, samples: &[f32]) -> usize {
        let accepted = samples.len().min(self.capacity() - self.len);
        let tail = (self.head + self.len) % self.capacity().max(1);
        let first = accepted.min(self.capacity() - tail);
        self.storage[tail..tail + first].copy_from_slice(&samples[..first]);
        self.storage[..accepted - first].copy_from_slice(&samples[first..accepted]);
        self.len += accepted;
        accepted
    }

    pub(crate) fn pop(&mut self, out: &mut [f32]) -> usize {
        let taken = out.len().min(self.len);
        let first = taken.min(self.capacity() - self.head);
        out[..first].copy_from_slice(&self.storage[self.head..self.head + first]);
        out[first..taken].copy_from_slice(&self.storage[..taken - first]);
        self.head = (self.head + taken) % self.capacity().max(1);
        self.len -= taken;
        taken
    }

    pub(crate) fn clear(&mut self) -> usize {
        let dropped = self.len;
        self.head = 0;
        self.len = 0;
        dropped
    }
}
