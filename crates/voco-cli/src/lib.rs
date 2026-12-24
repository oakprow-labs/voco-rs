//! The `voco` command: a half-duplex spoken conversation from the command line.
//!
//! So far it plays recorded files to the [`HalfDuplexEngine`](voco_engine::HalfDuplexEngine) in
//! place of a microphone, one file per turn, over stand-ins for the models. `docs/cli.md`
//! describes the program.

mod args;
mod error;
mod print;
mod run;

pub use args::{Command, Middle, TalkOptions, parse};
pub use error::CliError;
pub use run::{Stages, talk};
