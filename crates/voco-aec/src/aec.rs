use crate::AecError;

/// A synchronous acoustic echo canceller that works on fixed-length frames.
///
/// The far end is what the speaker plays; the near end is what the microphone
/// captures, echo included. The caller feeds each far-end frame with
/// [`push_far_end`](Aec::push_far_end) and each capture frame with
/// [`process`](Aec::process). Every frame holds exactly
/// [`frame_len`](Aec::frame_len) mono samples at
/// [`sample_rate`](Aec::sample_rate); [`Reframer`](crate::Reframer) cuts
/// arbitrary chunks into such frames.
///
/// A call with a slice of any other length fails with
/// [`AecError::InvalidFrameLength`]. A backend may also fail with
/// [`AecError::Backend`].
pub trait Aec {
    /// The sample rate in hertz that every frame is expected to have.
    fn sample_rate(&self) -> u32;

    /// The number of samples in every frame passed to this canceller.
    fn frame_len(&self) -> usize;

    /// Gives the canceller one frame of what the speaker is playing.
    ///
    /// Fails with [`AecError::InvalidFrameLength`] if `frame` does not hold
    /// exactly [`frame_len`](Aec::frame_len) samples.
    fn push_far_end(&mut self, frame: &[f32]) -> Result<(), AecError>;

    /// Cancels the echo in one capture frame `near` and writes the result to
    /// `out`.
    ///
    /// Fails with [`AecError::InvalidFrameLength`] if `near` or `out` does not
    /// hold exactly [`frame_len`](Aec::frame_len) samples.
    fn process(&mut self, near: &[f32], out: &mut [f32]) -> Result<(), AecError>;

    /// Forgets everything learned from earlier frames, as at the start of a
    /// new call.
    fn reset(&mut self);
}
