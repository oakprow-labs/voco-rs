//! The `voco` command: a half-duplex spoken conversation from the command line.
//!
//! So far it plays recorded files to the [`HalfDuplexEngine`](voco_engine::HalfDuplexEngine) in
//! place of a microphone, one file per turn. `docs/cli.md` describes the program.

mod args;
mod backends;
mod error;
mod print;
mod run;

use std::ffi::OsString;
use std::io::Write;

use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_vad::EarshotVad;

use backends::Variables;

pub use args::{BenchOptions, Command, Middle, TalkOptions, parse};
pub use error::CliError;
pub use run::{Stages, talk};

const NOTICE: &str = include_str!("../../../NOTICE");

/// Runs the program with `args`, which start after its name, and returns its exit code: 0 if all
/// went well, 1 if the run failed and 2 for a bad command line.
///
/// `variables` looks up an environment variable, as [`std::env::var_os`] does. `out` gets what was
/// said, the help or the credits, and `err` what went wrong. It must run on a tokio runtime with
/// time and I/O enabled.
pub async fn run(
    args: impl IntoIterator<Item = impl Into<OsString>>,
    variables: impl Fn(&str) -> Option<OsString>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match execute(args, &variables, out, err).await {
        Ok(()) => 0,
        Err(error) => {
            // There is nowhere left to report that this could not be written.
            _ = writeln!(err, "voco: {error}");
            if matches!(error, CliError::Usage(_)) {
                _ = writeln!(err, "Run 'voco --help' for the flags.");
            }
            error.exit_code()
        }
    }
}

async fn execute(
    args: impl IntoIterator<Item = impl Into<OsString>>,
    variables: Variables<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    let text = match parse(args)? {
        Command::Talk(options) => {
            let stages = backends::build(&options, variables, err)?;
            let vad = EarshotVad::new(CAPTURE_SAMPLE_RATE)
                .map_err(|e| CliError::Failed(e.to_string()))?;
            return talk(&options, stages, vad, out, err).await;
        }
        Command::Bench(_) => return Err(CliError::Failed("not built yet".into())),
        Command::Credits => NOTICE,
        Command::Help => args::HELP,
    };
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| CliError::Failed(format!("cannot write the text: {e}")))
}
