/// Settings of the Phonon backend.
///
/// Build one from [`Default`] and the `with_*` setters.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PhononOptions {
    /// How much the voice varies from one reading to the next: finite and 0.0 or more, where
    /// 0.0 always takes the likeliest sound. Default 0.3.
    pub temperature: f32,
}

impl Default for PhononOptions {
    fn default() -> Self {
        Self { temperature: 0.3 }
    }
}

impl PhononOptions {
    /// Sets [`PhononOptions::temperature`].
    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }
}
