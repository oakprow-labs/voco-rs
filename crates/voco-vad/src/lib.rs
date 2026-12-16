//! Voice activity detection and end-of-turn hold logic.
//!
//! [`Vad`] scores audio frames; [`EarshotVad`] is the pure-Rust backend (built on the
//! `earshot` crate) and [`Endpointer`] turns scores into [`VadEvent`]s. [`TurnEndDetector`]
//! decides how long silence must last to end a turn, from a transcript tail and an
//! optional [`TurnEndModel`] probability.

mod earshot_vad;
mod endpointer;
mod error;
mod turn_end;
mod vad;

pub use earshot_vad::EarshotVad;
pub use endpointer::{Endpointer, EndpointerConfig, VadEvent};
pub use error::VadError;
pub use turn_end::{
    HoldConfig, TextCue, TurnEndDecision, TurnEndDetector, TurnEndError, TurnEndModel,
    predict_completion, text_cue,
};
pub use vad::Vad;
