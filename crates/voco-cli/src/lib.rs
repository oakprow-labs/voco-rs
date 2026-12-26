//! The `voco` command: a half-duplex spoken conversation from the command line.
//!
//! So far it plays recorded files to the [`HalfDuplexEngine`](voco_engine::HalfDuplexEngine) in
//! place of a microphone, one file per turn. [`bench()`] measures on test clips how fast the
//! replies begin. `docs/cli.md` describes the program.

mod args;
mod backends;
mod bench;
mod error;
mod hardware;
mod hidden;
mod print;
mod run;

use std::ffi::OsString;
use std::io::Write;

use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_testdata::LoadedClip;
use voco_vad::EarshotVad;

use backends::Variables;

pub use args::{BenchOptions, Command, Middle, TalkOptions, parse};
pub use bench::bench;
pub use error::CliError;
pub use run::{Stages, talk};

const NOTICE: &str = include_str!("../../../NOTICE");

/// Runs the program with `args`, which start after its name, and returns its exit code: 0 if all
/// went well, 1 if the run failed and 2 for a bad command line.
///
/// `variables` looks up an environment variable, as [`std::env::var_os`] does. `out` gets what was
/// said, the report, the help or the credits, and `err` what went wrong. It must run on a tokio
/// runtime with time and I/O enabled.
pub async fn run(
    args: impl IntoIterator<Item = impl Into<OsString>>,
    variables: impl Fn(&str) -> Option<OsString>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match execute(args, bench::clips, &variables, out, err).await {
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

fn detector() -> Result<EarshotVad, CliError> {
    EarshotVad::new(CAPTURE_SAMPLE_RATE).map_err(|e| CliError::Failed(e.to_string()))
}

/// Does what [`run`] describes. `clips` reads what `voco bench` plays.
async fn execute(
    args: impl IntoIterator<Item = impl Into<OsString>>,
    clips: impl FnOnce() -> Result<Vec<LoadedClip>, CliError>,
    variables: Variables<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    let text = match parse(args)? {
        Command::Talk(options) => {
            let (stt, tts) = (&options.stt_dir, &options.tts_dir);
            let stages = backends::build(&options.middle, stt, tts, variables, err)?;
            return talk(&options, stages, detector()?, out, err).await;
        }
        Command::Bench(options) => {
            let clips = clips()?;
            let stages = bench::stages(&options, variables, err)?;
            return bench(&options, stages, detector()?, &clips, out, err).await;
        }
        Command::Credits => NOTICE,
        Command::Help => args::HELP,
    };
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| CliError::Failed(format!("cannot write the text: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real clips are missing on CI. The program builds its stages before it finds that there
    /// is nothing to play, so a bench without clips shows what they are built from.
    #[tokio::test]
    async fn a_bench_heeds_the_variables_and_names_its_stand_ins() {
        let without_clips = async |variable: &str| {
            let set = |name: &str| (name == variable).then(|| "no-such-dir".into());
            let (line, mut err) = (["bench", "--mid", "echo"], Vec::new());
            let run = execute(line, || Ok(Vec::new()), &set, &mut Vec::new(), &mut err).await;
            let error = run.unwrap_err().to_string();
            (error, String::from_utf8(err).unwrap())
        };
        let (error, notes) = without_clips("").await;
        assert_eq!(error, "there is no clip to play");
        assert!(notes.starts_with("voco: the speech models are stand-ins"));
        for (variable, stage, stand_in) in [
            ("VOCO_STT_WENET_DIR", "speech-to-text", "text-to-speech"),
            ("VOCO_PHONON_DIR", "text-to-speech", "speech-to-text"),
        ] {
            let (error, notes) = without_clips(variable).await;
            let start = format!("{stage} cannot start: ");
            assert!(error.starts_with(&start), "{error}");
            assert!(error.contains("no-such-dir"), "{error}");
            let start = format!("voco: {stand_in} is a stand-in");
            assert!(notes.starts_with(&start), "{notes}");
        }
    }
}
