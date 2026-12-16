use crate::AecError;

/// Cuts audio chunks of any length into frames of exactly `frame_len`
/// samples, in order, keeping the samples short of a frame for the next push.
///
/// The frame buffer is allocated once in [`Reframer::new`]; `push`, `flush`,
/// `flush_padded` and `reset` never allocate, so it can run on an audio
/// thread. Frames are handed to a callback, borrowed either from the pushed
/// chunk or from the internal buffer.
#[derive(Clone, Debug)]
pub struct Reframer {
    buf: Vec<f32>,
    pending: usize,
}

impl Reframer {
    /// The longest frame `new` accepts: one second at 192 kHz.
    pub const MAX_FRAME_LEN: usize = 192_000;

    /// Makes a reframer for frames of `frame_len` samples.
    ///
    /// Fails with [`AecError::InvalidConfig`] if `frame_len` is zero or more
    /// than [`Reframer::MAX_FRAME_LEN`].
    pub fn new(frame_len: usize) -> Result<Self, AecError> {
        if frame_len == 0 {
            return Err(AecError::InvalidConfig(
                "frame length must be non-zero".into(),
            ));
        }
        if frame_len > Self::MAX_FRAME_LEN {
            return Err(AecError::InvalidConfig(format!(
                "frame length {frame_len} is over the maximum of {}",
                Self::MAX_FRAME_LEN
            )));
        }
        Ok(Self {
            buf: vec![0.0; frame_len],
            pending: 0,
        })
    }

    /// The number of samples in every frame this reframer hands out.
    pub fn frame_len(&self) -> usize {
        self.buf.len()
    }

    /// The number of samples held back for the next frame, always less than
    /// [`Reframer::frame_len`].
    pub fn pending(&self) -> usize {
        self.pending
    }

    /// Adds `chunk` to the stream and calls `on_frame` once per complete
    /// frame, in order, and returns how many frames it was called with. If
    /// `on_frame` fails, the push stops, the rest of the chunk and any
    /// remainder are dropped as by [`Reframer::reset`], and the error is
    /// returned.
    pub fn push<F>(&mut self, chunk: &[f32], mut on_frame: F) -> Result<usize, AecError>
    where
        F: FnMut(&[f32]) -> Result<(), AecError>,
    {
        let frame_len = self.buf.len();
        let mut rest = chunk;
        let mut frames = 0;
        if self.pending > 0 {
            let take = rest.len().min(frame_len - self.pending);
            self.buf[self.pending..self.pending + take].copy_from_slice(&rest[..take]);
            self.pending += take;
            rest = &rest[take..];
            if self.pending < frame_len {
                return Ok(0);
            }
            self.pending = 0;
            on_frame(&self.buf)?;
            frames += 1;
        }
        let mut whole = rest.chunks_exact(frame_len);
        for frame in whole.by_ref() {
            on_frame(frame)?;
            frames += 1;
        }
        let tail = whole.remainder();
        self.buf[..tail.len()].copy_from_slice(tail);
        self.pending = tail.len();
        Ok(frames)
    }

    /// Drops the samples held back for the next frame.
    pub fn reset(&mut self) {
        self.pending = 0;
    }

    /// Returns the remainder as a short frame (empty if nothing is pending)
    /// and empties it.
    pub fn flush(&mut self) -> &[f32] {
        let len = std::mem::take(&mut self.pending);
        &self.buf[..len]
    }

    /// Returns the remainder padded with zeros to a whole frame and empties
    /// it, or `None` if nothing is pending.
    pub fn flush_padded(&mut self) -> Option<&[f32]> {
        let len = std::mem::take(&mut self.pending);
        if len == 0 {
            return None;
        }
        self.buf[len..].fill(0.0);
        Some(&self.buf)
    }
}
