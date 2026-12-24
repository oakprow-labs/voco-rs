use std::fmt;
use std::io::{self, Write};
use std::time::Duration;

use futures::executor::block_on_stream;
use futures::{StreamExt, stream};
use voco_audio::{AudioError, InputCallback, Resampler};
use voco_core::{AudioFrame, CancelToken, Stt, SttEvent};
use voco_testdata::Audio;

use crate::recordings::{SaveFolder, SavedRecordings};
use crate::tape::Tape;
use crate::{Change, Comparison, LINES, Problem, above_background_db, check, compare};

const LONGEST_SECONDS: usize = 30;
/// Between the Enter that starts a recording and NOW, so that the key is not heard.
const BEFORE_NOW: Duration = Duration::from_millis(300);
/// Taken off the end of a recording, where the key that ended it is heard.
const KEY_PRESS_MS: usize = 150;
/// Below this a microphone is almost always a Bluetooth headset.
const USUAL_RATE: u32 = 44_100;

const INTRO: &str = "\
Microphone test. You read ten short lines aloud, first in a quiet room and then with noise, and
see which words speech-to-text got wrong. It takes about ten minutes.
";

const NOT_SAVED: &str = "\
Your voice stays on this computer. It is kept in memory only, never saved and never sent.";

const SAVED: &str = "\
You asked for your recordings to be saved. This program never sends them, but if the folder is
copied to a service such as iCloud, so are they.";

const KEYS: &str = "\
Where a letter is offered, type it and press Enter. Ctrl-C ends the test at once.
";

/// The name of each round, which is also in the names of its recordings, and what to do before it.
pub(crate) const ROUNDS: [(&str, &str); 2] = [
    (
        "quiet",
        "\
Round 1 of 2: quiet. Switch off music, television and fans, and close the window. Sit where you
usually sit and speak as you usually speak.",
    ),
    (
        "noise",
        "\
Round 2 of 2: with noise. Switch on a fan, a running tap, or music without singing on your phone,
one or two metres away, and leave it on for the whole round. It should be easy to hear, but
quieter than your voice. Avoid other voices, because the model writes them down too. Stay where
you are; the lines are the same.",
    ),
];

/// What a microphone delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Format {
    pub sample_rate: u32,
    pub channels: usize,
}

impl Format {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        Self {
            sample_rate,
            channels,
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz, channels: {}", self.sample_rate, self.channels)
    }
}

/// The microphones of this computer, or a stand-in for them in a test.
pub trait Microphones {
    /// The names of all microphones, the system's own choice first.
    fn names(&mut self) -> Result<Vec<String>, AudioError>;
    /// Opens a microphone by name, in place of the one open before.
    fn open(&mut self, name: &str) -> Result<Format, AudioError>;
    /// Sends the sound of the open microphone, mixed to one channel, to `sink`.
    fn start(&mut self, sink: InputCallback) -> Result<(), AudioError>;
    /// Lets time pass while the microphone runs.
    fn wait(&mut self, time: Duration);
}

/// The speech-to-text model to try.
#[non_exhaustive]
pub struct Model<'a> {
    pub stt: &'a dyn Stt,
    pub name: &'a str,
    /// What is known about its errors, to hold the result against.
    pub known_errors: &'a str,
}

impl<'a> Model<'a> {
    pub fn new(stt: &'a dyn Stt, name: &'a str, known_errors: &'a str) -> Self {
        Self {
            stt,
            name,
            known_errors,
        }
    }
}

/// Reads one line from the keyboard. `None` when the keyboard is closed.
pub type Keyboard<'a> = &'a mut dyn FnMut() -> io::Result<Option<String>>;

/// Runs the whole test: choice of microphone, sound check, both rounds, summary.
///
/// If there is a folder to save to, each reading is saved before the reader is asked whether to
/// go on, in place of an earlier one of the same line. So the folder has the readings of the
/// summary, and after Ctrl-C, which leaves no summary, those until then.
///
/// # Errors
///
/// Returns a text for the user when the model, the terminal or saving fails. What was read until
/// then is summed up first, even a reading that could not be saved. A microphone that fails is no
/// error: the reader can connect it again or choose another.
pub fn run(
    microphones: &mut dyn Microphones,
    model: &Model,
    save_to: Option<&SaveFolder>,
    keyboard: Keyboard,
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut session = Session {
        microphones,
        model,
        save_to,
        keyboard,
        out,
    };
    let mut rounds = ROUNDS.map(Round::new);
    let ended = session.all(&mut rounds);
    finish(&rounds, ended, model, save_to, out)
}

/// Runs the comparison and the summary on the recordings of an earlier test, without a microphone.
/// A line without a recording is left out.
///
/// # Errors
///
/// Returns a text for the user when a recording, the model or the terminal fails. What was heard
/// until then is summed up first.
pub fn run_saved(
    recordings: &SavedRecordings,
    model: &Model,
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut rounds = ROUNDS.map(Round::new);
    let ended = hear_saved(recordings, model, &mut rounds, out);
    finish(&rounds, ended, model, None, out)
}

fn hear_saved(
    recordings: &SavedRecordings,
    model: &Model,
    rounds: &mut [Round],
    out: &mut dyn Write,
) -> Result<(), End> {
    let place = recordings.0.display();
    writeln!(out, "Trying the recordings in {place} again.")?;
    for round in rounds {
        for (number, line) in (1..).zip(LINES) {
            let recorded = recordings.load(round.name, number).map_err(End::Failed)?;
            if let Some(recorded) = recorded {
                show_line(round.name, number, line, out)?;
                let format = format!("saved recordings, {} Hz", recorded.sample_rate);
                let reading = hear(model, (number, line), &recorded, format, out)?;
                round.readings.push(reading);
            }
        }
    }
    Ok(())
}

/// Shows the summary and how to delete what was saved, however the test ended, and turns its end
/// into the result of the program.
fn finish(
    rounds: &[Round],
    ended: Result<(), End>,
    model: &Model,
    save_to: Option<&SaveFolder>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut written = summary(rounds, model, out);
    if let (Ok(()), Some(folder)) = (&written, save_to) {
        written = writeln!(out, "\n{folder}");
    }
    match ended {
        Err(End::Failed(why)) => Err(why),
        _ => written.map_err(|e| e.to_string()),
    }
}

/// Why the test is over before its last line.
enum End {
    Quit,
    Failed(String),
}

impl From<io::Error> for End {
    fn from(error: io::Error) -> Self {
        Self::Failed(format!("The terminal failed: {error}"))
    }
}

impl From<AudioError> for End {
    fn from(error: AudioError) -> Self {
        Self::Failed(format!("The sound cannot be used: {}", reason(error)))
    }
}

fn reason(error: AudioError) -> String {
    match error {
        AudioError::Device(why) | AudioError::InvalidConfig(why) | AudioError::Resample(why) => why,
        other => format!("{other:?}"),
    }
}

struct Session<'a> {
    microphones: &'a mut dyn Microphones,
    model: &'a Model<'a>,
    save_to: Option<&'a SaveFolder>,
    keyboard: Keyboard<'a>,
    out: &'a mut dyn Write,
}

struct Open {
    name: String,
    format: Format,
    tape: Tape,
}

struct Round {
    name: &'static str,
    instructions: &'static str,
    readings: Vec<Reading>,
    read_again: usize,
}

impl Round {
    fn new((name, instructions): (&'static str, &'static str)) -> Self {
        Self {
            name,
            instructions,
            readings: Vec::new(),
            read_again: 0,
        }
    }
}

struct Reading {
    /// The number of the line.
    number: usize,
    format: String,
    heard: String,
    comparison: Comparison,
    above_background_db: f32,
}

impl Session<'_> {
    fn all(&mut self, rounds: &mut [Round]) -> Result<(), End> {
        writeln!(self.out, "{INTRO}")?;
        match self.save_to {
            Some(folder) => writeln!(self.out, "{SAVED}\n\n{folder}\n")?,
            None => writeln!(self.out, "{NOT_SAVED}")?,
        }
        writeln!(self.out, "{KEYS}")?;
        let mut microphone = self.ready_microphone()?;
        for round in rounds {
            writeln!(self.out, "\n{}", round.instructions)?;
            self.ask("Enter: begin.")?;
            for (number, line) in (1..).zip(LINES) {
                show_line(round.name, number, line, self.out)?;
                self.read_aloud((number, line), &mut microphone, round)?;
            }
        }
        Ok(())
    }

    /// Asks which microphone to use and checks that it hears a voice.
    fn ready_microphone(&mut self) -> Result<Open, End> {
        let mut microphone = self.choose_microphone()?;
        loop {
            writeln!(
                self.out,
                "\nSound check. If macOS asks whether your terminal may use the microphone, allow \
                 it.\n\n    One, two, three, four, five.\n"
            )?;
            let Some(sound) = self.record(&mut microphone)? else {
                continue;
            };
            show_level(&for_model(self.model.stt, &sound)?, self.out)?;
            let answer =
                self.ask("Enter: go on.  r: check again.  m: another microphone.  q: stop.")?;
            if answer.starts_with('m') {
                microphone = self.choose_microphone()?;
            } else if !answer.starts_with('r') {
                return Ok(microphone);
            }
        }
    }

    /// Asks which microphone to use until one opens.
    fn choose_microphone(&mut self) -> Result<Open, End> {
        loop {
            let names = match self.microphones.names() {
                Ok(names) => names,
                Err(error) => {
                    writeln!(self.out, "{}", reason(error))?;
                    Vec::new()
                }
            };
            if names.is_empty() {
                writeln!(
                    self.out,
                    "No microphone was found. Connect one, and look for it in System Settings > \
                     Sound > Input."
                )?;
                self.ask("Enter: look again.  q: stop.")?;
                continue;
            }
            writeln!(self.out, "Microphones:")?;
            for (number, name) in (1..).zip(&names) {
                let note = if number == 1 {
                    " (the system's own choice)"
                } else {
                    ""
                };
                writeln!(self.out, "  {number}  {name}{note}")?;
            }
            let answer = self.ask("Enter: use number 1. Or type another number.")?;
            let number = if answer.is_empty() {
                Ok(1)
            } else {
                answer.parse::<usize>()
            };
            let name = number.ok().and_then(|n| names.get(n.checked_sub(1)?));
            let Some(name) = name else {
                writeln!(self.out, "There is no number {answer}.")?;
                continue;
            };
            if let Some(microphone) = self.open(name)? {
                return Ok(microphone);
            }
        }
    }

    /// Opens the microphone again, or another, once the reader has had time to connect it.
    fn reopen(&mut self, microphone: &mut Open) -> Result<(), End> {
        loop {
            let answer = self.ask("Enter: try again.  m: another microphone.  q: stop.")?;
            let opened = if answer.starts_with('m') {
                Some(self.choose_microphone()?)
            } else {
                self.open(&microphone.name)?
            };
            if let Some(opened) = opened {
                *microphone = opened;
                return Ok(());
            }
        }
    }

    /// Opens and starts a microphone. `None` if that fails, which has then been shown.
    fn open(&mut self, name: &str) -> Result<Option<Open>, End> {
        let opened = self.microphones.open(name).and_then(|format| {
            // Fails now, and not at the first recording, if the rate cannot be converted.
            to_accepted_rate(self.model.stt, format.sample_rate)?;
            let tape = Tape::new(LONGEST_SECONDS * format.sample_rate as usize);
            self.microphones.start(tape.sink())?;
            Ok((format, tape))
        });
        let (format, tape) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                writeln!(self.out, "{name} does not open: {}", reason(error))?;
                return Ok(None);
            }
        };
        writeln!(self.out, "Using {name}: {format}.")?;
        if format.sample_rate < USUAL_RATE {
            writeln!(
                self.out,
                "This rate is typical of a Bluetooth headset, whose microphone sounds like a \
                 telephone.\nThe test works with it, but the Mac's own microphone gives the model \
                 a better chance."
            )?;
        }
        if format.channels > 1 {
            writeln!(
                self.out,
                "The channels are mixed into one. A voice on only one of them becomes quieter, and \
                 distortion of it is not noticed."
            )?;
        }
        let name = name.into();
        Ok(Some(Open { name, format, tape }))
    }

    /// Records from one Enter to the next. `None` if there is nothing in it to transcribe. Any
    /// problem has then been shown.
    fn record(&mut self, microphone: &mut Open) -> Result<Option<Audio>, End> {
        self.ask("Press Enter, wait for NOW, then read it aloud.")?;
        microphone.tape.take();
        self.microphones.wait(BEFORE_NOW);
        let alive = !microphone.tape.take().is_empty();
        self.ask("NOW. Press Enter when you have finished.")?;
        let mut samples = microphone.tape.take();

        let rate = microphone.format.sample_rate;
        let nothing = !alive && samples.is_empty();
        let full = samples.len() >= LONGEST_SECONDS * rate as usize;
        if !full {
            let key_press = rate as usize * KEY_PRESS_MS / 1_000;
            samples.truncate(samples.len().saturating_sub(key_press));
        }
        let mut problems = check(&samples, rate);
        if nothing {
            problems = vec![Problem::NothingArrived];
        } else if full {
            problems.retain(|problem| *problem != Problem::EndCut);
            problems.push(Problem::Full);
        }
        for problem in &problems {
            writeln!(self.out, "{problem}")?;
        }
        if nothing || problems.contains(&Problem::PureSilence) {
            self.reopen(microphone)?;
        }
        if problems.iter().any(|problem| problem.is_unusable()) {
            return Ok(None);
        }
        Ok(Some(Audio {
            sample_rate: rate,
            samples,
        }))
    }

    /// Has one line read until the reader is content with it. Each reading takes the place of the
    /// one before in the round and in the folder.
    fn read_aloud(
        &mut self,
        line: (usize, &str),
        microphone: &mut Open,
        round: &mut Round,
    ) -> Result<(), End> {
        let lines_before = round.readings.len();
        loop {
            let Some(recorded) = self.record(microphone)? else {
                continue;
            };
            let format = microphone.format.to_string();
            let reading = hear(self.model, line, &recorded, format, self.out)?;
            // Only a new reading replaces the one before, so `r` and then `q` loses nothing.
            round.read_again += round.readings.drain(lines_before..).count();
            round.readings.push(reading);
            // Before the answer, because the reading counts whatever that is.
            if let Some(folder) = self.save_to {
                let saved = folder.save(round.name, line.0, &recorded);
                saved.map_err(End::Failed)?;
            }
            let answer = self.ask("Enter: go on.  r: read it again.  q: stop.")?;
            if !answer.starts_with('r') {
                return Ok(());
            }
        }
    }

    /// Shows a prompt and returns the answer in lower case.
    fn ask(&mut self, prompt: &str) -> Result<String, End> {
        write!(self.out, "{prompt} ")?;
        self.out.flush()?;
        let answer = (self.keyboard)()?.map(|answer| answer.trim().to_lowercase());
        match answer {
            Some(answer) if !answer.starts_with('q') => Ok(answer),
            _ => Err(End::Quit),
        }
    }
}

fn show_line(round: &str, number: usize, line: &str, out: &mut dyn Write) -> io::Result<()> {
    let lines = LINES.len();
    writeln!(
        out,
        "\n{round} round, line {number} of {lines}\n\n    {line}\n"
    )
}

/// Has the model transcribe a recording of a line, and shows and returns what came of it.
fn hear(
    model: &Model,
    (number, line): (usize, &str),
    recorded: &Audio,
    format: String,
    out: &mut dyn Write,
) -> Result<Reading, End> {
    let sound = for_model(model.stt, recorded)?;
    let heard = transcribe(model.stt, &sound)?;
    let comparison = compare(line, &heard);
    writeln!(out, "Heard: {}", or_nothing(&heard))?;
    writeln!(out, "{}", in_words(&comparison))?;
    let above_background_db = show_level(&sound, out)?;
    Ok(Reading {
        number,
        format,
        heard,
        comparison,
        above_background_db,
    })
}

fn show_level(sound: &AudioFrame, out: &mut dyn Write) -> io::Result<f32> {
    let above = above_background_db(&sound.samples, sound.sample_rate);
    writeln!(
        out,
        "Your voice is about {above:.0} dB above the background."
    )?;
    Ok(above)
}

fn summary(rounds: &[Round], model: &Model, out: &mut dyn Write) -> io::Result<()> {
    let readings = rounds.iter().flat_map(|round| &round.readings);
    let mut formats: Vec<_> = readings.map(|r| r.format.as_str()).collect();
    formats.dedup();
    if formats.is_empty() {
        return Ok(());
    }
    writeln!(
        out,
        "\n\nDone. To share the result, copy the part between the marks. It holds counts and \
         the words\nthat were heard, no sound.\n\n--- copy from here ---\nvoco microphone \
         test {}, {}, {}",
        env!("CARGO_PKG_VERSION"),
        model.name,
        formats.join(", then ")
    )?;
    for round in rounds.iter().filter(|round| !round.readings.is_empty()) {
        let (wrong, said) = wrong_of_said(&round.readings);
        let count = |kind: fn(&Change) -> bool| {
            let changes = round.readings.iter().flat_map(|r| &r.comparison.changes);
            changes.filter(|change| kind(change)).count()
        };
        let lines = round.readings.len();
        let above = round.readings.iter().map(|r| r.above_background_db);
        // Zero is left out: a saved recording does not tell.
        let read_again = match round.read_again {
            0 => String::new(),
            times => format!(" {times} read again,"),
        };
        writeln!(
            out,
            "{} round: {wrong} of {said} words wrong ({} misheard, {} missing, {} \
             added),{read_again} {lines} of {} lines, voice about {:.0} dB above the background",
            round.name,
            count(|change| matches!(change, Change::Misheard { .. })),
            count(|change| matches!(change, Change::Missing(_))),
            count(|change| matches!(change, Change::Added(_))),
            LINES.len(),
            above.sum::<f32>() / lines as f32,
        )?;
        for reading in &round.readings {
            writeln!(out, "  {}. {}", reading.number, or_nothing(&reading.heard))?;
        }
    }
    if rounds.iter().all(|round| !round.readings.is_empty()) {
        let (wrong, said) = wrong_of_said(rounds.iter().flat_map(|round| &round.readings));
        writeln!(out, "both rounds: {wrong} of {said} words wrong")?;
    }
    writeln!(
        out,
        "--- to here ---\n\n{}\nTen lines are a rough check and not a benchmark: one word more \
         or less is already more than\n1% of a round.",
        model.known_errors
    )
}

fn wrong_of_said<'a>(readings: impl IntoIterator<Item = &'a Reading>) -> (usize, usize) {
    readings.into_iter().fold((0, 0), |(wrong, said), reading| {
        let Comparison {
            changes,
            said: words,
        } = &reading.comparison;
        (wrong + changes.len(), said + words)
    })
}

fn or_nothing(heard: &str) -> &str {
    if heard.is_empty() { "(nothing)" } else { heard }
}

fn in_words(comparison: &Comparison) -> String {
    let (said, wrong) = (comparison.said, comparison.changes.len());
    if wrong == 0 {
        return format!("All {said} words right.");
    }
    let changes: Vec<_> = comparison.changes.iter().map(Change::to_string).collect();
    format!("{wrong} of {said} words wrong: {}", changes.join(", "))
}

/// What converts one recording at `rate` to a rate that the stage accepts, and that rate.
fn to_accepted_rate(stt: &dyn Stt, rate: u32) -> Result<(Resampler, u32), AudioError> {
    let accepted = stt.capabilities().sample_rates;
    let wanted = match accepted.first() {
        Some(&first) if !accepted.contains(&rate) => first,
        _ => rate,
    };
    Ok((Resampler::new(rate, wanted)?, wanted))
}

/// A recording as the model gets it.
fn for_model(stt: &dyn Stt, recorded: &Audio) -> Result<AudioFrame, AudioError> {
    let (mut resampler, rate) = to_accepted_rate(stt, recorded.sample_rate)?;
    let mut sound = resampler.process(&recorded.samples)?;
    sound.extend(resampler.finish()?);
    Ok(AudioFrame::new(sound, rate))
}

/// Everything the stage hears in one recording.
fn transcribe(stt: &dyn Stt, sound: &AudioFrame) -> Result<String, End> {
    let rate = sound.sample_rate;
    let frames: Vec<_> = sound
        .samples
        .chunks((rate as usize / 10).max(1))
        .map(|frame| AudioFrame::new(frame.to_vec(), rate))
        .collect();
    let mut heard = Vec::new();
    for event in block_on_stream(stt.run(stream::iter(frames).boxed(), CancelToken::new())) {
        let event = event.map_err(|e| End::Failed(format!("Speech-to-text failed: {e}")))?;
        if let SttEvent::Final { text, .. } = event.kind {
            heard.push(text);
        }
    }
    Ok(heard.join(" ").trim().into())
}
