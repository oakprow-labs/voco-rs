use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Bounded single-producer, single-consumer ring of `f32` samples with no
/// lock and no `unsafe`. `head` and `tail` only ever grow, so a slot is
/// `index % capacity` and a stale index can never look current. Any thread may
/// `clear`: it moves `head` forward, and a `pop` that raced with it sees its
/// own head swap fail and starts over.
#[derive(Debug)]
pub(crate) struct Ring {
    slots: Box<[AtomicU32]>,
    head: AtomicU64,
    tail: AtomicU64,
}

impl Ring {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicU64::new(0),
            tail: AtomicU64::new(0),
        }
    }

    pub(crate) fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// A `tail` read after `head` may include frames pushed into space freed
    /// by pops since, so the pair only counts if `head` has not moved.
    pub(crate) fn len(&self) -> usize {
        loop {
            let head = self.head.load(Ordering::Acquire);
            let tail = self.tail.load(Ordering::Acquire);
            if self.head.load(Ordering::Acquire) == head {
                return (tail - head) as usize;
            }
        }
    }

    /// Producer side: only one thread at a time may call this.
    pub(crate) fn push(&self, samples: &[f32]) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let free = self.capacity() - (tail - head) as usize;
        let accepted = samples.len().min(free);
        for (offset, sample) in (tail..).zip(&samples[..accepted]) {
            self.slots[self.slot(offset)].store(sample.to_bits(), Ordering::Relaxed);
        }
        self.tail.store(tail + accepted as u64, Ordering::Release);
        accepted
    }

    /// Consumer side: only one thread at a time may call this.
    pub(crate) fn pop(&self, out: &mut [f32]) -> usize {
        loop {
            let head = self.head.load(Ordering::Acquire);
            let tail = self.tail.load(Ordering::Acquire);
            let taken = out.len().min((tail - head) as usize);
            if taken == 0 {
                return 0;
            }
            for (offset, sample) in (head..).zip(&mut out[..taken]) {
                *sample = f32::from_bits(self.slots[self.slot(offset)].load(Ordering::Relaxed));
            }
            let next = head + taken as u64;
            if self
                .head
                .compare_exchange(head, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return taken;
            }
        }
    }

    pub(crate) fn clear(&self) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.fetch_max(tail, Ordering::AcqRel);
        tail.saturating_sub(head) as usize
    }

    fn slot(&self, index: u64) -> usize {
        (index % self.slots.len() as u64) as usize
    }
}
