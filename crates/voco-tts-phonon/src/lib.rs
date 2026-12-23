//! Text-to-speech with the Phonon 31m English model.

mod engine;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called once a model can be opened")
)]
mod files;
mod options;
mod phrase;
mod run;

pub use options::PhononOptions;
