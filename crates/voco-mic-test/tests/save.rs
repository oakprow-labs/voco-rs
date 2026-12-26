//! `--save`: which recordings are written, and which folders are refused.
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::Path;

use common::{
    BEGIN, ENTER, FakeStt, LINE, READ, Scratch, Step, Studio, all, run_and_save, run_test, spoken,
    summary, tone,
};
use voco_mic_test::{LINES, Model, SaveFolder, run};
use voco_testdata::{Audio, read_wav};

/// Reads a line in half the time that [`READ`] takes.
const READ_FAST: Step = (Some(fast), "");
const AGAIN: Step = (None, "r");
const STOP: Step = (None, "q");

fn fast(rate: u32) -> Vec<f32> {
    tone(rate, 1.0, 0.1)
}

fn studio() -> Studio {
    Studio::new(&[("Microphone", 48_000)])
}

/// Runs the test, and at each prompt does something before the reader answers. The prompts are
/// counted from 1.
fn run_and_at_each_prompt(
    folder: &SaveFolder,
    steps: Vec<Step>,
    mut act: impl FnMut(usize),
) -> (Result<(), String>, String) {
    let (studio, stt) = (studio(), FakeStt::perfect(1));
    let mut reader = studio.reader(steps);
    let mut prompt = 0;
    let mut keyboard = || {
        prompt += 1;
        act(prompt);
        reader()
    };
    let mut out = Vec::new();
    let ended = run(
        &mut studio.clone(),
        &Model::new(&stt, "a fake model", ""),
        Some(folder),
        &mut keyboard,
        &mut out,
    );
    (ended, String::from_utf8(out).unwrap())
}

/// The file of a line that was read once, in this way.
fn file_after(reading: Step) -> Vec<u8> {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [&BEGIN[..], &[ENTER, reading, ENTER]].concat();
    let (ended, _) = run_and_save(&studio(), &FakeStt::perfect(1), Some(&folder), steps);
    assert_eq!(ended, Ok(()));
    fs::read(scratch.0.join("quiet-01.wav")).unwrap()
}

fn saved(file: &Path) -> Audio {
    read_wav(&fs::read(file).unwrap()).unwrap()
}

fn refusal(folder: &Path) -> String {
    SaveFolder::create(folder).err().unwrap()
}

#[test]
fn a_whole_test_leaves_one_file_for_each_line_of_each_round() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0.join("voice")).unwrap();
    let (ended, _) = run_and_save(&studio(), &FakeStt::perfect(2), Some(&folder), all());
    assert_eq!(ended, Ok(()));
    let mut expected = Vec::new();
    for round in ["noise", "quiet"] {
        expected.extend((1..=LINES.len()).map(|number| format!("{round}-{number:02}.wav")));
    }
    assert_eq!(scratch.files("voice"), expected);
}

/// The model gets 16 kHz; the file has what the microphone delivered, less the last 0.15 s.
#[test]
fn a_file_has_the_sound_at_the_microphones_rate() {
    for rate in [24_000, 44_100, 48_000] {
        let scratch = Scratch::new();
        let folder = SaveFolder::create(&scratch.0).unwrap();
        let studio = Studio::new(&[("Microphone", rate)]);
        let steps = [&BEGIN[..], &LINE].concat();
        let (ended, _) = run_and_save(&studio, &FakeStt::perfect(1), Some(&folder), steps);
        assert_eq!(ended, Ok(()));
        let audio = saved(&scratch.0.join("quiet-01.wav"));
        assert_eq!(audio.sample_rate, rate);
        let expected = rate as usize * 185 / 100;
        assert!(audio.samples.len().abs_diff(expected) <= rate as usize / 50);
        let same = |(got, said): (&f32, &f32)| (got - said).abs() <= 1.0 / 32_768.0;
        assert!(audio.samples.iter().zip(&spoken(rate)).all(same), "{rate}");
    }
}

/// Whole files are compared, because a tail of the longer recording would not be heard.
#[test]
fn a_line_read_again_leaves_only_the_last_reading() {
    for (first, second) in [(READ, READ_FAST), (READ_FAST, READ)] {
        let scratch = Scratch::new();
        let folder = SaveFolder::create(&scratch.0).unwrap();
        let again = [ENTER, first, AGAIN, ENTER, second, ENTER];
        let steps = [&BEGIN[..], &again].concat();
        let stt = FakeStt::new(["stop", LINES[0]].map(|text| Ok(text.into())));
        let (_, printed) = run_and_save(&studio(), &stt, Some(&folder), steps);
        let summary = summary(&printed);
        assert!(summary.contains("0 of 7 words wrong"));
        assert!(summary.contains("1 read again, 1 of 10 lines"));
        assert_eq!(scratch.files(""), ["quiet-01.wav"]);
        let file = fs::read(scratch.0.join("quiet-01.wav")).unwrap();
        assert!(file == file_after(second));
    }
}

/// `r` alone does not take a reading out of the summary, so its recording stays too.
#[test]
fn a_recording_given_up_stays_until_there_is_a_new_one() {
    for given_up in [&[STOP][..], &[ENTER, STOP], &[ENTER, ENTER, STOP]] {
        let scratch = Scratch::new();
        let folder = SaveFolder::create(&scratch.0).unwrap();
        let steps = [&BEGIN[..], &[ENTER, READ, AGAIN], given_up].concat();
        let (ended, printed) = run_and_save(&studio(), &FakeStt::perfect(1), Some(&folder), steps);
        assert_eq!(ended, Ok(()));
        let summary = summary(&printed);
        assert!(summary.contains("0 of 7 words wrong"));
        assert!(summary.contains("1 of 10 lines"));
        assert!(!summary.contains("read again"));
        assert_eq!(scratch.files(""), ["quiet-01.wav"]);
        let file = fs::read(scratch.0.join("quiet-01.wav")).unwrap();
        assert!(file == file_after(READ));
    }
}

/// Ctrl-C ends the program at a prompt, so this is also what it leaves behind.
#[test]
fn a_recording_is_saved_before_the_reader_answers() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [&BEGIN[..], &[ENTER, READ, AGAIN], &LINE, &[STOP]].concat();
    let mut files = Vec::new();
    let (ended, _) = run_and_at_each_prompt(&folder, steps, |_| files.push(scratch.files("")));
    assert_eq!(ended, Ok(()));
    let lines: Vec<_> = files.iter().map(Vec::len).collect();
    assert_eq!(lines, [0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1]);
}

/// `/dev/full` stands for a full disk. It takes the place of the file that is written first.
#[cfg(target_os = "linux")]
#[test]
fn a_recording_that_cannot_be_written_leaves_the_one_before_as_it_was() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [
        &BEGIN[..],
        &[ENTER, READ, AGAIN],
        &[ENTER, READ_FAST, ENTER],
    ]
    .concat();
    let after_the_first = BEGIN.len() + 3;
    let (ended, printed) = run_and_at_each_prompt(&folder, steps, |prompt| {
        if prompt == after_the_first {
            let unfinished = scratch.0.join("quiet-01.part");
            std::os::unix::fs::symlink("/dev/full", unfinished).unwrap();
        }
    });
    assert!(
        ended
            .unwrap_err()
            .contains("quiet-01.wav could not be saved")
    );
    assert!(summary(&printed).contains("1 read again, 1 of 10 lines"));
    assert_eq!(scratch.files(""), ["quiet-01.wav"]);
    let file = fs::read(scratch.0.join("quiet-01.wav")).unwrap();
    assert!(file == file_after(READ));
}

#[test]
fn a_line_that_counts_when_the_reader_stops_is_saved() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [&BEGIN[..], &LINE, &[ENTER, READ, STOP]].concat();
    let (_, printed) = run_and_save(&studio(), &FakeStt::perfect(1), Some(&folder), steps);
    assert!(summary(&printed).contains("2 of 10 lines"));
    assert!(!printed.contains("line 3 of 10"));
    assert_eq!(scratch.files(""), ["quiet-01.wav", "quiet-02.wav"]);
}

#[test]
fn the_sound_check_and_a_recording_of_no_use_are_not_saved() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [&BEGIN[..], &[ENTER, ENTER]].concat();
    let (_, printed) = run_and_save(&studio(), &FakeStt::perfect(0), Some(&folder), steps);
    assert!(printed.contains("That was too short."));
    assert!(scratch.files("").is_empty());
}

#[test]
fn it_says_where_the_recordings_are_and_how_to_delete_them_first_and_last() {
    let scratch = Scratch::new();
    let path = scratch.0.join("Ada's voice");
    let folder = SaveFolder::create(&path).unwrap();
    let steps = [&BEGIN[..], &LINE].concat();
    let (_, printed) = run_and_save(&studio(), &FakeStt::perfect(1), Some(&folder), steps);
    let place = format!("\n    {}\n", path.display());
    let quoted = scratch.0.join("Ada'\\''s voice");
    let command = format!("\n    rm -rf '{}'\n", quoted.display());
    let first = printed.split("Microphones:").next().unwrap();
    let last = printed.split("--- to here ---").nth(1).unwrap();
    for part in [first, last] {
        assert!(part.contains(&place), "{part}");
        assert!(part.contains(&command), "{part}");
    }
    assert!(first.contains("iCloud"));
    assert!(!printed.contains("never saved"));
    assert!(!summary(&printed).contains("voice'"));
}

#[test]
fn it_says_how_to_delete_the_folder_even_if_nothing_was_read() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0.join("voice")).unwrap();
    let steps = vec![ENTER, STOP];
    let (_, printed) = run_and_save(&studio(), &FakeStt::perfect(0), Some(&folder), steps);
    assert!(!printed.contains("copy from here"));
    assert!(printed.ends_with(&format!("\n{folder}\n")));
}

#[test]
fn without_a_folder_it_promises_that_nothing_is_saved() {
    let steps = [&BEGIN[..], &LINE].concat();
    let (_, printed) = run_test(&studio(), &FakeStt::perfect(1), steps);
    assert!(printed.contains("never saved"));
    assert!(!printed.contains("rm -rf"));
}

#[test]
fn a_recording_that_cannot_be_saved_ends_the_test_after_the_summary_so_far() {
    let scratch = Scratch::new();
    let path = scratch.0.join("voice");
    let folder = SaveFolder::create(&path).unwrap();
    fs::remove_dir(&path).unwrap();
    let steps = [&BEGIN[..], &LINE, &LINE].concat();
    let (ended, printed) = run_and_save(&studio(), &FakeStt::perfect(1), Some(&folder), steps);
    assert!(ended.unwrap_err().contains("quiet-01.wav"));
    assert!(summary(&printed).contains("1 of 10 lines"));
}

/// `.git` is a directory in a repository, and a file in a worktree or a submodule of one.
#[test]
fn a_folder_inside_a_git_work_tree_is_refused_and_not_made() {
    for git_is_a_file in [false, true] {
        let scratch = Scratch::new();
        let git = scratch.0.join("repository/.git");
        fs::create_dir_all(scratch.0.join("repository/deep/empty")).unwrap();
        if git_is_a_file {
            fs::write(git, "gitdir: elsewhere").unwrap();
        } else {
            fs::create_dir(git).unwrap();
        }
        for inside in ["repository", "repository/deep/empty", "repository/deep/new"] {
            let why = refusal(&scratch.0.join(inside));
            assert!(why.contains("git"), "{inside}: {why}");
        }
        assert_eq!(scratch.files("repository/deep"), ["empty"]);
        assert!(SaveFolder::create(&scratch.0.join("beside")).is_ok());
    }
}

#[cfg(unix)]
#[test]
fn a_link_into_a_git_work_tree_is_refused() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new();
    fs::create_dir_all(scratch.0.join("repository/.git")).unwrap();
    fs::create_dir(scratch.0.join("repository/empty")).unwrap();
    symlink("repository/empty", scratch.0.join("link")).unwrap();
    symlink("nowhere", scratch.0.join("broken")).unwrap();
    assert!(refusal(&scratch.0.join("link")).contains("git"));
    assert!(refusal(&scratch.0.join("link/new")).contains("git"));
    refusal(&scratch.0.join("broken"));
    assert!(scratch.files("repository/empty").is_empty());
}

/// A link to itself stands for every `.git` that cannot be examined.
#[cfg(unix)]
#[test]
fn a_folder_is_refused_when_nobody_can_tell_whether_git_has_it() {
    let scratch = Scratch::new();
    let git = scratch.0.join(".git");
    std::os::unix::fs::symlink(&git, &git).unwrap();
    let why = refusal(&scratch.0.join("voice"));
    let reason = format!(
        "cannot be used, because {} cannot be examined",
        git.display()
    );
    assert!(why.contains(&reason), "{why}");
    assert_eq!(scratch.files(""), [".git"]);
}

/// The command that deletes it has to work from every other folder too.
#[cfg(unix)]
#[test]
fn a_folder_named_from_here_is_shown_in_full() {
    let scratch = Scratch::new();
    let here = std::env::current_dir().unwrap();
    let up: std::path::PathBuf = here.components().skip(1).map(|_| "..").collect();
    let relative = up.join(scratch.0.strip_prefix("/").unwrap()).join("voice");
    let folder = SaveFolder::create(&relative).unwrap();
    assert_eq!(scratch.files(""), ["voice"]);
    let full = scratch.0.join("voice").display().to_string();
    assert!(folder.to_string().contains(&format!("rm -rf '{full}'")));
}

/// So that no recording of an earlier test is replaced, and the folder can be deleted as a whole.
#[test]
fn a_folder_with_something_in_it_is_refused() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [&BEGIN[..], &LINE].concat();
    let (ended, _) = run_and_save(&studio(), &FakeStt::perfect(1), Some(&folder), steps);
    assert_eq!(ended, Ok(()));
    assert!(refusal(&scratch.0).contains("not empty"));
    let file = scratch.0.join("quiet-01.wav");
    assert!(refusal(&file).contains("not a folder"));

    fs::rename(file, scratch.0.join("letter.txt")).unwrap();
    assert!(refusal(&scratch.0).contains("not empty"));
}

/// Finder leaves a `.DS_Store` behind in a folder that looks empty.
#[test]
fn a_folder_that_looks_empty_on_a_mac_is_taken() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join(".DS_Store"), "").unwrap();
    assert!(SaveFolder::create(&scratch.0).is_ok());
}

#[test]
fn a_folder_whose_parent_is_missing_is_refused() {
    let scratch = Scratch::new();
    refusal(&scratch.0.join("missing/voice"));
    refusal(Path::new(""));
    assert!(scratch.files("").is_empty());
}
