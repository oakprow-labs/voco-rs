//! The microphone test on the real microphone, with the WeNet model.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use voco_audio::{AudioError, CpalInput, InputCallback};
use voco_mic_test::{Format, Microphones, Model, run};
use voco_stt_wenet::{WenetOptions, WenetStt};

const USAGE: &str = "\
usage: voco-mic-test [--model DIRECTORY]

DIRECTORY holds the two files of the speech-to-text model. Default: voco-wenet in your home
directory. docs/mic-test.md has every step.";

/// The sources are in `docs/mic-test.md`.
const KNOWN_ERRORS: &str = "\
For comparison, words that this model gets wrong in books read aloud, recorded well:
  4.5%  published by WeNet, on a whole test set
  4.9%  measured by us, on 50 recordings of that set
  9.9%  the same 50 with a hiss 15 dB below the voice
   58%  the same 50 with a hiss 5 dB below the voice";

fn main() -> ExitCode {
    match test() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("\n{why}");
            ExitCode::FAILURE
        }
    }
}

fn test() -> Result<(), String> {
    let directory = model_directory()?;
    if cfg!(debug_assertions) {
        println!("This is a slow build. Stop it with Ctrl-C and add --release to the command.");
    }
    println!("Loading the model from {} ...\n", directory.display());
    let stt = WenetStt::load(&directory, WenetOptions::default())
        .map_err(|e| format!("{e}\n\ndocs/mic-test.md says how to get the model."))?;
    let model = Model {
        stt: &stt,
        name: "WeNet U2++ (32-bit)",
        known_errors: KNOWN_ERRORS,
    };
    let mut lines = io::stdin().lines();
    run(
        &mut SystemMicrophones::default(),
        &model,
        &mut || lines.next().transpose(),
        &mut io::stdout(),
    )
}

fn model_directory() -> Result<PathBuf, String> {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next(), arguments.next()) {
        (None, ..) => std::env::home_dir()
            .map(|home| home.join("voco-wenet"))
            .ok_or_else(|| USAGE.into()),
        (Some(option), Some(directory), None) if option == "--model" => Ok(directory.into()),
        _ => Err(USAGE.into()),
    }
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
        let format = Format {
            sample_rate: microphone.sample_rate(),
            channels: microphone.channels(),
        };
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
