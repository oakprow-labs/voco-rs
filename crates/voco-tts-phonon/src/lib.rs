//! Text-to-speech with the Phonon 31m English model, on the CPU.
//!
//! The crate is being built in steps. So far it holds the options, the check of the model
//! files, and the run loop that turns phrases into audio and stops at once on a cancel; the
//! loop is tested on a fake speech engine. The next step adds the real engine and a way to
//! open [`PhononTts`].

mod engine;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called once a model can be opened")
)]
mod files;
mod options;
mod phrase;
mod run;
mod speeches;
mod tts;

pub use options::PhononOptions;
pub use tts::PhononTts;
