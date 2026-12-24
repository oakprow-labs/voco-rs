use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::Duration;

use crate::CliError;
use crate::hidden::{self, HIDDEN};

const TIME_LIMITS: RangeInclusive<u32> = 1..=3600;
const TALK_TIME_LIMIT: Duration = Duration::from_secs(600);
/// Long enough for the most repeats, which take about half an hour with the echo.
const BENCH_TIME_LIMIT: Duration = Duration::from_secs(3600);
const REPEATS: RangeInclusive<u32> = 1..=10;

pub(crate) const HELP: &str = "\
voco: a spoken conversation from the command line

  voco talk --in FILE --mid echo    play recorded speech and answer it
  voco talk --in FILE --llm-url URL --llm-model NAME
                                    let a language model answer
  voco bench --mid echo             measure how fast replies to test clips begin
  voco credits                      print the licence notices
  voco --help                       print this text

Flags of voco talk:
  --in FILE            a recording of one user turn, mono 16-bit WAV (PCM) or
                       FLAC; repeat the flag for more turns
  --out FILE           write everything that was played to this WAV file

Flags of voco bench:
  --repeat COUNT       play all clips this many times, 1 to 10 (default 1)
  --hardware NAME      the name of the machine in the report (default: its CPU and
                       system)

Flags of both:
  --stt-dir DIR        the files of the WeNet speech-to-text model
  --tts-dir DIR        the files of the Phonon text-to-speech model
  --mid echo           answer with what was heard, without a language model
  --llm-url URL        the server that answers, up to its /chat/completions;
                       OpenAI-compatible, such as http://localhost:8080/v1
  --llm-model NAME     the model it should use
  --system TEXT        instructions for that model
  --time-limit SECONDS stop the whole run after this long, 1 to 3600
                       (default 600 for talk, 3600 for bench)

Variables of both:
  VOCO_STT_WENET_DIR   used where there is no --stt-dir
  VOCO_PHONON_DIR      used where there is no --tts-dir
  VOCO_LLM_API_KEY     the key for the server of --llm-url, if it wants one

Nothing is downloaded. Without the files of a model a simple stand-in takes its
place.

Exit codes: 0 every file or clip got a reply, 1 the run failed, 2 bad command
line.
";

/// The flags of every command that holds a conversation. Each may be given once.
const COMMON: [&str; 7] = [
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
    /// Measure how fast the replies begin.
    Bench(BenchOptions),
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

/// The settings of `voco bench`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BenchOptions {
    /// How many times all clips are played, at least once. Default 1.
    pub repeat: u32,
    /// The name of the machine in the report. If it is `None`, the report has what the system
    /// says of itself.
    pub hardware: Option<String>,
    /// What answers the clips.
    pub middle: Middle,
    /// As [`TalkOptions::stt_dir`].
    pub stt_dir: Option<PathBuf>,
    /// As [`TalkOptions::tts_dir`].
    pub tts_dir: Option<PathBuf>,
    /// The run is stopped once it has lasted this long. Default 3600 s.
    pub time_limit: Duration,
}

/// What answers the user.
///
/// `Debug` hides what stands before an `@` and after a `?` in the address, such as a password or a
/// key.
#[derive(Clone, PartialEq, Eq)]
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

impl fmt::Debug for Middle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Echo => f.write_str("Echo"),
            Self::OpenAiCompat { url, model, system } => f
                .debug_struct("OpenAiCompat")
                .field("url", &hidden::address(url))
                .field("model", model)
                .field("system", system)
                .finish(),
        }
    }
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
        (Some("bench"), _) => parse_bench(rest).map(Command::Bench),
        (Some("credits"), None) => Ok(Command::Credits),
        (Some("help"), None) => Ok(Command::Help),
        (Some(name @ ("credits" | "help")), Some(extra)) => Err(usage(format!(
            "{name} takes no more: {}",
            repeated(extra, |_| false)
        ))),
        _ => Err(usage(format!(
            "unknown command {}",
            repeated(command, |_| false)
        ))),
    }
}

/// `arg` as a refusal repeats it. It hides what may be a secret in an address, and the value in
/// `--name=value` if it does not know the name, because that may be a key.
fn repeated(arg: &OsStr, knows: impl Fn(&str) -> bool) -> String {
    let arg = arg.to_string_lossy();
    match arg.split_once('=') {
        Some((name, value)) if name.starts_with('-') => {
            let value = if knows(name) {
                &hidden::address(value)
            } else {
                HIDDEN
            };
            format!("{name}={value}")
        }
        _ => hidden::address(&arg),
    }
}

fn parse_talk(args: &[OsString]) -> Result<TalkOptions, CliError> {
    let mut flags = Flags::read(args, Some("--in"), &["--out"])?;
    let options = TalkOptions {
        output: flags.path("--out"),
        stt_dir: flags.path("--stt-dir"),
        tts_dir: flags.path("--tts-dir"),
        time_limit: flags.time_limit(TALK_TIME_LIMIT)?,
        middle: flags.middle()?,
        inputs: flags.repeated.into_iter().map(PathBuf::from).collect(),
    };
    if options.inputs.is_empty() {
        return Err(usage(
            "nothing to hear: give a recording with --in, the microphone does not work in this \
             version yet",
        ));
    }
    Ok(options)
}

fn parse_bench(args: &[OsString]) -> Result<BenchOptions, CliError> {
    let mut flags = Flags::read(args, None, &["--repeat", "--hardware"])?;
    let hardware = flags.text("--hardware")?;
    if hardware.as_ref().is_some_and(|name| name.trim().is_empty()) {
        return Err(usage("--hardware takes the name of a machine"));
    }
    Ok(BenchOptions {
        repeat: flags.number("--repeat", REPEATS, "")?.unwrap_or(1),
        hardware,
        stt_dir: flags.path("--stt-dir"),
        tts_dir: flags.path("--tts-dir"),
        time_limit: flags.time_limit(BENCH_TIME_LIMIT)?,
        middle: flags.middle()?,
    })
}

/// The flags of a command line with their values.
struct Flags {
    single: BTreeMap<&'static str, OsString>,
    /// The values of the flag that may be repeated.
    repeated: Vec<OsString>,
}

impl Flags {
    /// Takes the [`COMMON`] flags, those in `more`, which may be given once too, and `repeatable`.
    fn read(
        args: &[OsString],
        repeatable: Option<&str>,
        more: &[&'static str],
    ) -> Result<Self, CliError> {
        let mut flags = Self {
            single: BTreeMap::new(),
            repeated: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let single = COMMON.iter().chain(more).find(|flag| arg == *flag);
            if single.is_none() && repeatable.is_none_or(|flag| arg != flag) {
                let knows = |name: &str| {
                    let mut names = COMMON.iter().chain(more).copied().chain(repeatable);
                    names.any(|flag| flag == name)
                };
                return Err(usage(format!("unknown flag {}", repeated(arg, knows))));
            }
            // A file whose name starts with two hyphens can be written as ./--name.
            let value = args
                .next()
                .filter(|value| !value.as_encoded_bytes().starts_with(b"--"))
                .ok_or_else(|| usage(format!("{} needs a value", arg.display())))?
                .clone();
            match single {
                None => flags.repeated.push(value),
                Some(flag) => {
                    if flags.single.insert(flag, value).is_some() {
                        return Err(usage(format!("{flag} was given twice")));
                    }
                }
            }
        }
        Ok(flags)
    }

    fn path(&mut self, flag: &str) -> Option<PathBuf> {
        self.single.remove(flag).map(PathBuf::from)
    }

    fn text(&mut self, flag: &str) -> Result<Option<String>, CliError> {
        let text = self.single.remove(flag).map(OsString::into_string);
        text.transpose()
            .map_err(|_| usage(format!("{flag} takes text in UTF-8")))
    }

    fn number(
        &mut self,
        flag: &str,
        range: RangeInclusive<u32>,
        unit: &str,
    ) -> Result<Option<u32>, CliError> {
        let Some(value) = self.text(flag)? else {
            return Ok(None);
        };
        match value.parse() {
            Ok(number) if range.contains(&number) => Ok(Some(number)),
            _ => Err(usage(format!(
                "{flag} takes {} to {}{unit}, not {:?}",
                range.start(),
                range.end(),
                hidden::address(&value)
            ))),
        }
    }

    fn time_limit(&mut self, default: Duration) -> Result<Duration, CliError> {
        let seconds = self.number("--time-limit", TIME_LIMITS, " whole seconds")?;
        Ok(seconds.map_or(default, |seconds| Duration::from_secs(seconds.into())))
    }

    fn middle(&mut self) -> Result<Middle, CliError> {
        middle(
            self.text("--mid")?,
            self.text("--llm-url")?,
            self.text("--llm-model")?,
            self.text("--system")?,
        )
    }
}

fn middle(
    mid: Option<String>,
    url: Option<String>,
    model: Option<String>,
    system: Option<String>,
) -> Result<Middle, CliError> {
    if let Some(name) = mid.as_ref().filter(|name| *name != "echo") {
        let name = hidden::address(name);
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
