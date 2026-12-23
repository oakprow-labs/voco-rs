use std::iter;
use std::path::Path;

use ptts::checkpoint::read_config;
use ptts::preprocess::{Lang, Normalize};
use ptts::synth::{DeviceKind, Quant, Synth};
use voco_core::Error;

use crate::PhononOptions;
use crate::engine::{Engine, SAMPLE_RATE, Speech};
use crate::files::{CONFIG, TOKENIZER, VOICE, WEIGHTS};

#[cfg(test)]
mod tests;

const VOICE_NAME: &str = "default";
/// How `ptts` rewrites a text before the model reads it.
const NORMALIZE: Normalize = Normalize::for_lang(Lang::En);

/// The Phonon model, run by the `ptts` crate.
pub(crate) struct Model(Synth);

impl Model {
    /// Loads the model from the files in `dir`, which have been checked, and speaks a word, so
    /// that a model that cannot run fails here and the first reply does not wait for the voice
    /// to be set up.
    pub(crate) fn load(dir: &Path, options: &PhononOptions) -> Result<Self, Error> {
        let config = read_config(dir.join(CONFIG.name)).map_err(failed)?;
        let model = Synth::builder(config, dir.join(WEIGHTS.name), NORMALIZE)
            .tokenizer_file(dir.join(TOKENIZER.name))
            .add_voice(VOICE_NAME, dir.join(VOICE.name))
            .voice(VOICE_NAME)
            .device(DeviceKind::Cpu)
            .quant(Quant::Q80)
            .temperature(options.temperature)
            .build()
            .map_err(failed)?;
        if model.sample_rate() != SAMPLE_RATE {
            let text = format!("the model speaks at {} Hz", model.sample_rate());
            return Err(Error::Backend(text));
        }
        model.say("Ready.").map_err(failed)?;
        Ok(Self(model))
    }
}

impl Engine for Model {
    fn speak(&self, text: &str) -> Result<Speech, Error> {
        if is_silent(text) {
            return Ok(Box::new(iter::empty()));
        }
        let speech = self.0.stream(text).map_err(failed)?;
        Ok(Box::new(speech.map(|chunk| chunk.map_err(failed))))
    }
}

/// Whether no letter or digit is left once `ptts` has removed what it does not read, such as
/// emoji. It refuses a text of which nothing is left.
fn is_silent(text: &str) -> bool {
    !NORMALIZE.apply(text).chars().any(char::is_alphanumeric)
}

fn failed(error: ptts::Error) -> Error {
    Error::Backend(format!("phonon: {error}"))
}
