//! The microphone test on the real microphone, with the WeNet model.

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use voco_audio::{AudioError, CpalInput, InputCallback};
use voco_mic_test::{
    Format, Microphones, Model, Options, SaveFolder, SavedRecordings, run, run_saved,
};
use voco_stt_wenet::{WenetOptions, WenetStt};

const USAGE: &str = "\
usage: voco-mic-test [--model DIRECTORY] [--save DIRECTORY | --from DIRECTORY]

  --model  where the two files of the speech-to-text model are, if not in voco-wenet in your
           home directory
  --save   save what you read in this directory, which has to be new or empty
  --from   try the recordings saved in this directory again, without a microphone

docs/mic-test.md has every step.";

/// The sources are in `docs/mic-test.md`.
const KNOWN_ERRORS: &str = "\
For comparison, words that this model gets wrong in books read aloud, recorded well:
  4.5%  published by WeNet, on a whole test set
  4.9%  measured by us, on 50 recordings of that set
  9.9%  the same 50 in a hiss, where this test shows the voice about 21 dB above it
   58%  the same 50 in a louder hiss, where it shows about 11 dB";

fn main() -> ExitCode {
    match test() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            // If nobody can read this, the exit code still tells.
            _ = writeln!(io::stderr(), "\n{why}");
            ExitCode::FAILURE
        }
    }
}

fn test() -> Result<(), String> {
    let options = Options::parse(std::env::args_os().skip(1)).ok_or(USAGE)?;
    let in_home = || std::env::home_dir().map(|home| home.join("voco-wenet"));
    let directory = options.model.or_else(in_home).ok_or(USAGE)?;
    // Both before the model, which takes a moment to load.
    let save_to = options.save.as_deref().map(SaveFolder::create);
    let save_to = save_to.transpose()?;
    let recordings = options.from.as_deref().map(SavedRecordings::find);
    let recordings = recordings.transpose()?;
    let mut out = io::stdout();
    let closed = |e: io::Error| format!("The terminal failed: {e}");
    if cfg!(debug_assertions) {
        let slow = "This is a slow build. Stop it with Ctrl-C and add --release to the command.";
        writeln!(out, "{slow}").map_err(closed)?;
    }
    writeln!(out, "Loading the model from {} ...\n", directory.display()).map_err(closed)?;
    let stt = WenetStt::load(&directory, WenetOptions::default())
        .map_err(|e| format!("{e}\n\ndocs/mic-test.md says how to get the model."))?;
    let model = Model::new(&stt, "WeNet U2++ (32-bit)", KNOWN_ERRORS);
    if let Some(recordings) = recordings {
        return run_saved(&recordings, &model, &mut out);
    }
    let mut lines = io::stdin().lines();
    run(
        &mut SystemMicrophones::default(),
        &model,
        save_to.as_ref(),
        &mut || lines.next().transpose(),
        &mut out,
    )
}

#[derive(Default)]
struct SystemMicrophones(Option<CpalInput>);

impl Microphones for SystemMicrophones {
    fn names(&mut self) -> Result<Vec<String>, AudioError> {
        CpalInput::names()
    }

    fn open(&mut self, name: &str) -> Result<Format, AudioError> {
        self.0 = None;
        let microphone = CpalInput::open(name)?;
        let format = Format::new(microphone.sample_rate(), microphone.channels());
        self.0 = Some(microphone);
        Ok(format)
    }

    fn start(&mut self, sink: InputCallback) -> Result<(), AudioError> {
        match &mut self.0 {
            Some(microphone) => microphone.start(sink),
            None => Err(AudioError::Device("no microphone is open".into())),
        }
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}
