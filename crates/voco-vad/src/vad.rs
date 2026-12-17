use crate::VadError;

/// A synchronous voice activity detector that scores one fixed-size frame of mono audio at a time.
///
/// A backend is built for one sample rate and one frame length. The trait is object safe.
pub trait Vad {
    /// Sample rate in hertz that the backend expects its frames at.
    fn sample_rate(&self) -> u32;
    /// Number of samples every frame passed to [`Vad::process`] must have.
    fn frame_len(&self) -> usize;
    /// Scores one frame and returns the speech probability, from 0.0 (no speech) to 1.0.
    ///
    /// # Errors
    ///
    /// Returns [`VadError::InvalidFrameLength`] when `frame` does not have
    /// [`Vad::frame_len`] samples; the detector state is unchanged in that case.
    /// A backend may also return [`VadError::NonFiniteSample`] for a frame with a
    /// NaN or infinite sample, again without changing its state; [`crate::EarshotVad`] does.
    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError>;
    /// Clears the backend's internal state, as if no frame had been seen.
    fn reset(&mut self);
}
