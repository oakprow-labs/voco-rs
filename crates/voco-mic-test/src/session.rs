use std::io::{self, Write};
use std::time::Duration;

use futures::executor::block_on_stream;
use futures::{StreamExt, stream};
use voco_audio::{AudioError, InputCallback, Resampler};
use voco_core::{AudioFrame, CancelToken, Stt, SttEvent};

use crate::tape::Tape;
use crate::{Change, Comparison, LINES, Problem, Sound, check, compare};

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

Your voice stays on this computer. It is kept in memory only, never saved and never sent.
Where a letter is offered, type it and press Enter. Ctrl-C ends the test at once.
";

/// The name of each round and what to do before it.
const ROUNDS: [(&str, &str); 2] = [
    (
        "quiet round",
        "\
Round 1 of 2: quiet. Switch off music, television and fans, and close the window. Sit where you
usually sit and speak as you usually speak.",
    ),
    (
        "noise round",
        "\
Round 2 of 2: with noise. Switch on a fan, a running tap, or music without singing on your phone,
one or two metres away, and leave it on for the whole round. It should be easy to hear, but
quieter than your voice. Avoid other voices, because the model writes them down too. Stay where
you are; the lines are the same.",
    ),
];

/// What a microphone delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub sample_rate: u32,
    pub channels: usize,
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
pub struct Model<'a> {
    pub stt: &'a dyn Stt,
    pub name: &'a str,
    /// What is known about its errors, to hold the result against.
    pub known_errors: &'a str,
}

/// Reads one line from the keyboard. `None` when the keyboard is closed.
pub type Keyboard<'a> = &'a mut dyn FnMut() -> io::Result<Option<String>>;

/// Runs the whole test: choice of microphone, sound check, both rounds, summary.
///
/// # Errors
///
/// Returns a text for the user when there is no microphone or when the microphone, the model or
/// the terminal fails. What was read until then is summed up first.
pub fn run(
    microphones: &mut dyn Microphones,
    model: &Model,
    keyboard: Keyboard,
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut session = Session {
        microphones,
        model,
        keyboard,
        out,
    };
    let mut rounds = ROUNDS.map(|(name, instructions)| Round {
        name,
        instructions,
        readings: Vec::new(),
        read_again: 0,
    });
    let ended = session.all(&mut rounds);
    match (session.summary(&rounds), ended) {
        (_, Err(End::Failed(why))) => Err(why),
        (written, _) => written.map_err(|e| e.to_string()),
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
        let why = match error {
            AudioError::Device(why)
            | AudioError::InvalidConfig(why)
            | AudioError::Resample(why) => why,
            other => format!("{other:?}"),
        };
        Self::Failed(format!("The microphone failed: {why}"))
    }
}

struct Session<'a> {
    microphones: &'a mut dyn Microphones,
    model: &'a Model<'a>,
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

struct Reading {
    format: Format,
    heard: String,
    comparison: Comparison,
    above_background_db: f32,
}

impl Session<'_> {
    fn all(&mut self, rounds: &mut [Round]) -> Result<(), End> {
        writeln!(self.out, "{INTRO}")?;
        let mut microphone = self.ready_microphone()?;
        for round in rounds {
            writeln!(self.out, "\n{}", round.instructions)?;
            self.ask("Enter: begin.")?;
            for (number, line) in (1..).zip(LINES) {
                let (name, lines) = (round.name, LINES.len());
                writeln!(
                    self.out,
                    "\n{name}, line {number} of {lines}\n\n    {line}\n"
                )?;
                self.read_aloud(line, &mut microphone, round)?;
            }
        }
        Ok(())
    }

    /// Asks which microphone to use, opens it and checks that it hears a voice.
    fn ready_microphone(&mut self) -> Result<Open, End> {
        let mut microphone = self.choose_microphone()?;
        loop {
            writeln!(
                self.out,
                "\nSound check. If macOS asks whether your terminal may use the microphone, allow \
                 it.\n\n    One, two, three, four, five.\n"
            )?;
            let sound = self.record(&mut microphone)?;
            let offer = match &sound {
                Some((_, sound)) => {
                    self.show_level(sound)?;
                    "Enter: go on.  r: check again.  m: another microphone.  q: stop."
                }
                None => "Enter: check again.  m: another microphone.  q: stop.",
            };
            let answer = self.ask(offer)?;
            if answer.starts_with('m') {
                microphone = self.choose_microphone()?;
            } else if sound.is_some() && !answer.starts_with('r') {
                return Ok(microphone);
            }
        }
    }

    fn choose_microphone(&mut self) -> Result<Open, End> {
        let names = self.microphones.names()?;
        if names.is_empty() {
            return Err(End::Failed(
                "No microphone was found. Connect one, and look for it in System Settings > Sound \
                 > Input."
                    .into(),
            ));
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
        let name = loop {
            let answer = self.ask("Enter: use number 1. Or type another number.")?;
            let number = if answer.is_empty() {
                Ok(1)
            } else {
                answer.parse::<usize>()
            };
            let name = number.ok().and_then(|n| names.get(n.checked_sub(1)?));
            match name {
                Some(name) => break name.clone(),
                None => writeln!(self.out, "There is no number {answer}.")?,
            }
        };
        let microphone = self.open(name)?;
        let Format {
            sample_rate,
            channels,
        } = microphone.format;
        writeln!(
            self.out,
            "Using {}: {sample_rate} Hz, channels: {channels}.",
            microphone.name
        )?;
        if sample_rate < USUAL_RATE {
            writeln!(
                self.out,
                "This rate is typical of a Bluetooth headset, whose microphone sounds like a \
                 telephone.\nThe test works with it, but the Mac's own microphone gives the model \
                 a better chance."
            )?;
        }
        if channels > 2 {
            writeln!(
                self.out,
                "The channels are mixed into one, so a voice on only one of them becomes quieter."
            )?;
        }
        Ok(microphone)
    }

    fn open(&mut self, name: String) -> Result<Open, End> {
        let format = self.microphones.open(&name)?;
        let tape = Tape::new(LONGEST_SECONDS * format.sample_rate as usize);
        self.microphones.start(tape.sink())?;
        Ok(Open { name, format, tape })
    }

    /// Records from one Enter to the next. `None` if there is nothing in it to transcribe. Any
    /// problem has then been shown.
    fn record(&mut self, microphone: &mut Open) -> Result<Option<(Vec<f32>, Sound)>, End> {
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
        let mut sound = check(&samples, rate);
        if nothing {
            sound.problems = vec![Problem::NothingArrived];
        } else if full {
            sound.problems.retain(|problem| *problem != Problem::EndCut);
            sound.problems.push(Problem::Full);
        }
        for problem in &sound.problems {
            writeln!(self.out, "{problem}")?;
        }
        if nothing || sound.problems.contains(&Problem::PureSilence) {
            *microphone = self.open(microphone.name.clone())?;
        }
        let usable = !sound.problems.iter().any(|problem| problem.is_unusable());
        Ok(usable.then_some((samples, sound)))
    }

    /// Has one line read until the reader is content with it, and adds it to the round.
    fn read_aloud(
        &mut self,
        line: &str,
        microphone: &mut Open,
        round: &mut Round,
    ) -> Result<(), End> {
        loop {
            let Some((samples, sound)) = self.record(microphone)? else {
                continue;
            };
            let format = microphone.format;
            let heard = transcribe(self.model.stt, samples, format.sample_rate)?;
            let comparison = compare(line, &heard);
            writeln!(self.out, "Heard: {}", or_nothing(&heard))?;
            writeln!(self.out, "{}", in_words(&comparison))?;
            self.show_level(&sound)?;
            round.readings.push(Reading {
                format,
                heard,
                comparison,
                above_background_db: sound.above_background_db,
            });
            let answer = self.ask("Enter: go on.  r: read it again.  q: stop.")?;
            if !answer.starts_with('r') {
                return Ok(());
            }
            round.readings.pop();
            round.read_again += 1;
        }
    }

    fn show_level(&mut self, sound: &Sound) -> io::Result<()> {
        let above = sound.above_background_db;
        writeln!(
            self.out,
            "Your voice is about {above:.0} dB above the background."
        )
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

    fn summary(&mut self, rounds: &[Round]) -> io::Result<()> {
        let Some(Reading { format, .. }) = rounds.iter().flat_map(|r| &r.readings).next() else {
            return Ok(());
        };
        writeln!(
            self.out,
            "\n\nDone. To share the result, copy the part between the marks. It holds counts and \
             the words\nthat were heard, no sound.\n\n--- copy from here ---\nvoco microphone \
             test {}, {}, {} Hz, channels: {}",
            env!("CARGO_PKG_VERSION"),
            self.model.name,
            format.sample_rate,
            format.channels
        )?;
        let mut all = Tally::default();
        for round in rounds.iter().filter(|round| !round.readings.is_empty()) {
            let tally = Tally::of(&round.readings);
            let lines = round.readings.len();
            let above = round.readings.iter().map(|r| r.above_background_db);
            writeln!(
                self.out,
                "{}: {} of {} words wrong ({} misheard, {} missing, {} added), {} read again, \
                 {lines} of {} lines, voice about {:.0} dB above the background",
                round.name,
                tally.wrong(),
                tally.said,
                tally.misheard,
                tally.missing,
                tally.added,
                round.read_again,
                LINES.len(),
                above.sum::<f32>() / lines as f32,
            )?;
            for (number, reading) in (1..).zip(&round.readings) {
                writeln!(self.out, "  {number}. {}", or_nothing(&reading.heard))?;
            }
            all = all.plus(&tally);
        }
        if rounds.iter().all(|round| !round.readings.is_empty()) {
            let (wrong, said) = (all.wrong(), all.said);
            writeln!(self.out, "both rounds: {wrong} of {said} words wrong")?;
        }
        writeln!(
            self.out,
            "--- to here ---\n\n{}\nTen lines are a rough check and not a benchmark: one word more \
             or less is already more than\n1% of a round.",
            self.model.known_errors
        )
    }
}

/// Word counts of one round or of both.
#[derive(Default)]
struct Tally {
    said: usize,
    misheard: usize,
    missing: usize,
    added: usize,
}

impl Tally {
    fn of(readings: &[Reading]) -> Self {
        let mut tally = Self::default();
        for Reading { comparison, .. } in readings {
            tally.said += comparison.said;
            for change in &comparison.changes {
                match change {
                    Change::Misheard { .. } => tally.misheard += 1,
                    Change::Missing(_) => tally.missing += 1,
                    Change::Added(_) => tally.added += 1,
                }
            }
        }
        tally
    }

    fn plus(self, other: &Self) -> Self {
        Self {
            said: self.said + other.said,
            misheard: self.misheard + other.misheard,
            missing: self.missing + other.missing,
            added: self.added + other.added,
        }
    }

    fn wrong(&self) -> usize {
        self.misheard + self.missing + self.added
    }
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

/// Everything the stage hears in one recording, given to it at a rate it accepts.
fn transcribe(stt: &dyn Stt, mut samples: Vec<f32>, mut rate: u32) -> Result<String, End> {
    let accepted = stt.capabilities().sample_rates;
    if let Some(&wanted) = accepted.first().filter(|_| !accepted.contains(&rate)) {
        let mut resampler = Resampler::new(rate, wanted)?;
        samples = resampler.process(&samples)?;
        samples.extend(resampler.finish()?);
        rate = wanted;
    }
    let frames: Vec<_> = samples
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
