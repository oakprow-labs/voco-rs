use std::fmt;

/// The smallest step of 16-bit audio. A working microphone always picks up more than this.
const SILENCE: f32 = 1.0 / 32_768.0;
const FULL_SCALE: f32 = 0.99;
const CLIPPED_SHARE: usize = 1_000;
const SHORTEST_MS: usize = 500;
/// Quieter speech costs the WeNet model words. Down to -40 dB it lost none in a trial, at -50 dB it
/// got 16 of 292 wrong in place of 11.
const QUIET_DB: f32 = -45.0;
const STANDS_OUT_DB: f32 = 12.0;
const FRAME_MS: usize = 50;
/// Speech in all of this many frames at an end of the recording counts as cut off.
const FRAMES_AT_END: usize = 2;

/// Something about a recording that makes its result doubtful. The text says what to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Problem {
    NothingArrived,
    PureSilence,
    TooShort,
    Quiet,
    Clipped,
    StartCut,
    EndCut,
    Full,
}

impl Problem {
    /// Whether there is nothing in the recording to transcribe.
    pub fn is_unusable(self) -> bool {
        matches!(
            self,
            Self::NothingArrived | Self::PureSilence | Self::TooShort
        )
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NothingArrived => {
                "The microphone sent nothing. If it was unplugged or switched off, connect it \
                 again first."
            }
            Self::PureSilence => {
                "The microphone gave pure silence. On a Mac this nearly always means that your \
                 terminal is not allowed to use it:\n  \
                 1. Open System Settings > Privacy & Security > Microphone.\n  \
                 2. Switch on the app you typed the command in, such as Terminal.\n  \
                 3. Quit that app with Cmd-Q, open it again and start this test again.\n\
                 If it was switched on already, look for a mute switch, or choose another \
                 microphone."
            }
            Self::TooShort => {
                "That was too short. Press Enter once, read the line, and press Enter once more."
            }
            Self::Quiet => {
                "Very quiet. Move closer, or turn up the input volume in System Settings > Sound \
                 > Input."
            }
            Self::Clipped => {
                "Too loud, so the sound is distorted. Move back a little, or turn down the input \
                 volume in System Settings > Sound > Input."
            }
            Self::StartCut => {
                "You may have begun before NOW appeared. The first word can be missing."
            }
            Self::EndCut => {
                "You may have pressed Enter before the last word was over. Wait a moment first."
            }
            Self::Full => "The recording stopped by itself after 30 seconds.",
        })
    }
}

/// What the samples of one recording say about it, before any speech-to-text.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Sound {
    pub problems: Vec<Problem>,
    /// How far the loud parts, taken as speech, lie above the quiet ones. Rough.
    pub above_background_db: f32,
}

/// Looks for problems in mono samples at `rate`, by simple measures of level.
pub fn check(samples: &[f32], rate: u32) -> Sound {
    let rate = rate as usize;
    let unusable = |problem| Sound {
        problems: vec![problem],
        above_background_db: 0.0,
    };
    if samples.len() * 1_000 < rate * SHORTEST_MS {
        return unusable(Problem::TooShort);
    }
    if samples.iter().all(|s| s.abs() < SILENCE) {
        return unusable(Problem::PureSilence);
    }

    let frames: Vec<f32> = samples
        .chunks_exact((rate * FRAME_MS / 1_000).max(1))
        .map(level_db)
        .collect();
    let mut sorted = frames.clone();
    sorted.sort_by(f32::total_cmp);
    let at = |percent| sorted[(sorted.len() - 1) * percent / 100];
    let (background, speech) = (at(10), at(95));
    let above_background_db = speech - background;

    let clipped = samples.iter().filter(|s| s.abs() >= FULL_SCALE).count();
    let judge_ends = above_background_db >= STANDS_OUT_DB;
    let is_speech = |db: &f32| *db > (speech + background) / 2.0;
    let mut first = frames.iter().take(FRAMES_AT_END);
    let mut last = frames.iter().rev().take(FRAMES_AT_END);
    let problems = [
        (speech < QUIET_DB, Problem::Quiet),
        (clipped * CLIPPED_SHARE >= samples.len(), Problem::Clipped),
        (judge_ends && first.all(is_speech), Problem::StartCut),
        (judge_ends && last.all(is_speech), Problem::EndCut),
    ];
    Sound {
        problems: problems
            .into_iter()
            .filter_map(|(found, problem)| found.then_some(problem))
            .collect(),
        above_background_db,
    }
}

/// The level of a frame in dB below full scale, at least -120.
fn level_db(frame: &[f32]) -> f32 {
    let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
    10.0 * power.max(1e-12).log10()
}
