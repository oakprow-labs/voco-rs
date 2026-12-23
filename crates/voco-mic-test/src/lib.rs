//! A test to run by hand: read ten lines into a real microphone, first in a quiet room and then
//! with noise, and see which words speech-to-text got wrong. `docs/mic-test.md` has the steps.

mod lines;
mod sound;
mod words;

pub use lines::LINES;
pub use sound::{Problem, Sound, check};
pub use words::{Change, Comparison, compare, words};
