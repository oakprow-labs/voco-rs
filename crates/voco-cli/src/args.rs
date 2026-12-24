use std::collections::BTreeMap;
use std::ffi::OsString;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::Duration;

use crate::CliError;

const TIME_LIMITS: RangeInclusive<u64> = 1..=3600;
const DEFAULT_TIME_LIMIT: Duration = Duration::from_secs(600);

pub(crate) const HELP: &str = "\
voco: a spoken conversation from the command line

  voco talk --in FILE --mid echo    play recorded speech and answer it
  voco talk --in FILE --llm-url URL --llm-model NAME
                                    let a language model answer
  voco credits                      print the licence notices
  voco --help                       print this text

Flags of voco talk:
  --in FILE            a recording of one user turn, mono 16-bit WAV (PCM) or
                       FLAC; repeat the flag for more turns
  --out FILE           write everything that was played to this WAV file
  --stt-dir DIR        the files of the WeNet speech-to-text model
  --tts-dir DIR        the files of the Phonon text-to-speech model
  --mid echo           answer with what was heard, without a language model
  --llm-url URL        the server that answers, up to its /chat/completions;
                       OpenAI-compatible, such as http://localhost:8080/v1
  --llm-model NAME     the model it should use
  --system TEXT        instructions for that model
  --time-limit SECONDS stop the whole talk after this long, 1 to 3600
                       (default 600)

Variables of voco talk:
  VOCO_STT_WENET_DIR   used where there is no --stt-dir
  VOCO_PHONON_DIR      used where there is no --tts-dir
  VOCO_LLM_API_KEY     the key for the server of --llm-url, if it wants one

Nothing is downloaded. Without the files of a model a simple stand-in takes its
place.

Exit codes: 0 every file got a reply, 1 the run failed, 2 bad command line.
";

/// The flags that may be given once. Each takes a value.
const SINGLE: [&str; 8] = [
    "--out",
    "--mid",
    "--stt-dir",
    "--tts-dir",
    "--llm-url",
    "--llm-model",
    "--system",
    "--time-limit",
];

/// What a command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command {
    /// Hold a conversation.
    Talk(TalkOptions),
    /// Print the licence notices.
    Credits,
    /// Print the help.
    Help,
}

/// The settings of `voco talk`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TalkOptions {
    /// The recordings to play, one per turn of the user.
    pub inputs: Vec<PathBuf>,
    /// Where to write everything that was played.
    pub output: Option<PathBuf>,
    /// What answers the user.
    pub middle: Middle,
    /// The directory of the speech-to-text model. If it is `None`, [`run`](crate::run) looks at
    /// the variable `VOCO_STT_WENET_DIR`.
    pub stt_dir: Option<PathBuf>,
    /// The directory of the text-to-speech model. If it is `None`, [`run`](crate::run) looks at
    /// the variable `VOCO_PHONON_DIR`.
    pub tts_dir: Option<PathBuf>,
    /// The talk is stopped once it has lasted this long. Default 600 s.
    pub time_limit: Duration,
}

/// What answers the user.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Middle {
    /// The words of the user again.
    Echo,
    /// A server with the OpenAI-compatible chat completions API.
    #[non_exhaustive]
    OpenAiCompat {
        /// Its address without the `/chat/completions` path.
        url: String,
        /// The name of the model it should use.
        model: String,
        /// Instructions for the model.
        system: Option<String>,
    },
}

fn usage(text: impl Into<String>) -> CliError {
    CliError::Usage(text.into())
}

/// Reads a command line, without the name of the program.
///
/// # Errors
///
/// Returns [`CliError::Usage`] for a command or flag it does not know, a flag that lacks its
/// value or is given twice, a value out of range, or flags that do not go together.
pub fn parse(args: impl IntoIterator<Item = impl Into<OsString>>) -> Result<Command, CliError> {
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Command::Help);
    }
    let Some((command, rest)) = args.split_first() else {
        return Err(usage("no command: try 'voco talk'"));
    };
    match (command.to_str(), rest.first()) {
        (Some("talk"), _) => parse_talk(rest).map(Command::Talk),
        (Some("credits"), None) => Ok(Command::Credits),
        (Some("help"), None) => Ok(Command::Help),
        (Some(name @ ("credits" | "help")), Some(extra)) => {
            Err(usage(format!("{name} takes no more: {}", extra.display())))
        }
        _ => Err(usage(format!("unknown command {}", command.display()))),
    }
}

fn parse_talk(args: &[OsString]) -> Result<TalkOptions, CliError> {
    let mut inputs = Vec::new();
    let mut given = BTreeMap::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let single = SINGLE.into_iter().find(|flag| arg == flag);
        if single.is_none() && arg != "--in" {
            return Err(usage(format!("unknown flag {}", arg.display())));
        }
        // A file whose name starts with two hyphens can be written as ./--name.
        let value = args
            .next()
            .filter(|value| !value.as_encoded_bytes().starts_with(b"--"))
            .ok_or_else(|| usage(format!("{} needs a value", arg.display())))?;
        match single {
            None => inputs.push(PathBuf::from(value)),
            Some(flag) => {
                if given.insert(flag, value.clone()).is_some() {
                    return Err(usage(format!("{flag} was given twice")));
                }
            }
        }
    }
    let output = given.remove("--out").map(PathBuf::from);
    let stt_dir = given.remove("--stt-dir").map(PathBuf::from);
    let tts_dir = given.remove("--tts-dir").map(PathBuf::from);
    let mut text = |flag: &str| {
        let text = given.remove(flag).map(OsString::into_string).transpose();
        text.map_err(|_| usage(format!("{flag} takes text in UTF-8")))
    };
    let time_limit = match text("--time-limit")? {
        None => DEFAULT_TIME_LIMIT,
        Some(value) => match value.parse() {
            Ok(seconds) if TIME_LIMITS.contains(&seconds) => Duration::from_secs(seconds),
            _ => {
                return Err(usage(format!(
                    "--time-limit takes {} to {} whole seconds, not {value:?}",
                    TIME_LIMITS.start(),
                    TIME_LIMITS.end()
                )));
            }
        },
    };
    let middle = middle(
        text("--mid")?,
        text("--llm-url")?,
        text("--llm-model")?,
        text("--system")?,
    )?;
    if inputs.is_empty() {
        return Err(usage(
            "nothing to hear: give a recording with --in, the microphone does not work in this \
             version yet",
        ));
    }
    Ok(TalkOptions {
        inputs,
        output,
        middle,
        stt_dir,
        tts_dir,
        time_limit,
    })
}

fn middle(
    mid: Option<String>,
    url: Option<String>,
    model: Option<String>,
    system: Option<String>,
) -> Result<Middle, CliError> {
    if let Some(name) = mid.as_ref().filter(|name| *name != "echo") {
        return Err(usage(format!("--mid takes echo, not {name:?}")));
    }
    let Some(url) = url else {
        return if model.is_some() {
            Err(usage("--llm-model needs --llm-url"))
        } else if system.is_some() {
            Err(usage("--system needs --llm-url"))
        } else if mid.is_some() {
            Ok(Middle::Echo)
        } else {
            Err(usage(
                "nothing answers the user: give --mid echo, or a server with --llm-url",
            ))
        };
    };
    if mid.is_some() {
        return Err(usage("--mid echo and --llm-url exclude each other"));
    }
    let lower = url.to_ascii_lowercase();
    if !["http://", "https://"].iter().any(|s| lower.starts_with(s)) {
        // Not repeated, because an address may hold a password.
        return Err(usage(
            "--llm-url takes an address that starts with http:// or https://",
        ));
    }
    let model = model.ok_or_else(|| usage("--llm-url needs --llm-model"))?;
    Ok(Middle::OpenAiCompat { url, model, system })
}
