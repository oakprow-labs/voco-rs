//! A test to run by hand: read ten lines into a real microphone, first in a quiet room and then
//! with noise, and see which words speech-to-text got wrong. `docs/mic-test.md` has the steps.

mod lines;
mod options;
mod recordings;
mod session;
mod sound;
mod tape;
mod words;

pub use lines::LINES;
pub use options::Options;
pub use recordings::{SaveFolder, SavedRecordings};
pub use session::{Format, Keyboard, Microphones, Model, run, run_saved};
pub use sound::{Problem, above_background_db, check};
pub use words::{Change, Comparison, compare, words};
