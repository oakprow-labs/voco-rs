use voco_core::Error;

/// The rate of all audio, in hertz.
pub(crate) const SAMPLE_RATE: u32 = 24_000;

/// The audio of one text, in chunks of any length.
///
/// `next` blocks while the model computes. Dropping it stops the model and blocks until it has
/// stopped.
pub(crate) type Speech = Box<dyn Iterator<Item = Result<Vec<f32>, Error>>>;

/// A model that speaks one text at a time per [`Speech`], and any number of them side by side.
pub(crate) trait Engine: Send + Sync {
    fn speak(&self, text: &str) -> Result<Speech, Error>;
}
