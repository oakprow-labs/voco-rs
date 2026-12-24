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
                 again first.\nIt also stops when another program changes its settings. Then just \
                 try again."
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

/// Looks for problems in mono samples at `rate`, by simple measures of level.
pub fn check(samples: &[f32], rate: u32) -> Vec<Problem> {
    if samples.len() * 1_000 < rate as usize * SHORTEST_MS {
        return vec![Problem::TooShort];
    }
    if samples.iter().all(|s| s.abs() < SILENCE) {
        return vec![Problem::PureSilence];
    }

    let frames = levels_db(samples, rate);
    let (background, speech) = background_and_speech(&frames);
    let clipped = samples.iter().filter(|s| s.abs() >= FULL_SCALE).count();
    let judge_ends = speech - background >= STANDS_OUT_DB;
    let is_speech = |db: &f32| *db > (speech + background) / 2.0;
    let mut first = frames.iter().take(FRAMES_AT_END);
    let mut last = frames.iter().rev().take(FRAMES_AT_END);
    let problems = [
        (speech < QUIET_DB, Problem::Quiet),
        (clipped * CLIPPED_SHARE >= samples.len(), Problem::Clipped),
        (judge_ends && first.all(is_speech), Problem::StartCut),
        (judge_ends && last.all(is_speech), Problem::EndCut),
    ];
    problems
        .into_iter()
        .filter_map(|(found, problem)| found.then_some(problem))
        .collect()
}

/// How far the loud parts of mono samples at `rate`, taken as speech, lie above the quiet ones.
///
/// In steady noise this is about 5 to 6 dB more than the ratio of the average powers of voice and
/// noise, because it takes the loudest parts of the voice.
pub fn above_background_db(samples: &[f32], rate: u32) -> f32 {
    let (background, speech) = background_and_speech(&levels_db(samples, rate));
    speech - background
}

fn background_and_speech(levels: &[f32]) -> (f32, f32) {
    let mut sorted = levels.to_vec();
    sorted.sort_by(f32::total_cmp);
    let Some(last) = sorted.len().checked_sub(1) else {
        return (0.0, 0.0);
    };
    (sorted[last * 10 / 100], sorted[last * 95 / 100])
}

fn levels_db(samples: &[f32], rate: u32) -> Vec<f32> {
    let frame = (rate as usize * FRAME_MS / 1_000).max(1);
    samples.chunks_exact(frame).map(level_db).collect()
}

/// The level of a frame in dB below full scale, at least -120.
fn level_db(frame: &[f32]) -> f32 {
    let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
    10.0 * power.max(1e-12).log10()
}
