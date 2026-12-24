//! The commands of the guide. Its reader pastes them without reading code, so they must do no more
//! than the guide says.

use std::ffi::OsString;

use voco_mic_test::Options;

/// The lines of every block of commands.
fn commands() -> Vec<&'static str> {
    let guide = include_str!("../../../docs/mic-test.md");
    let blocks = guide.split("```bash").skip(1);
    let commands: Vec<_> = blocks
        .filter_map(|block| block.split("```").next())
        .flat_map(str::lines)
        .map(str::trim)
        .filter(|command| !command.is_empty())
        .collect();
    assert!(commands.iter().any(|c| c.starts_with("cargo run")));
    commands
}

/// The terminal of a Mac runs zsh, which takes a typed `#` for a word like any other. After `rm`
/// each word of a comment would be one more thing to delete.
#[test]
fn no_command_has_a_comment() {
    for command in commands() {
        assert!(!command.contains('#'), "{command}");
    }
}

/// Without `-f`, `rm` asks about each file that git made read-only, and takes the next line that
/// was pasted for the answer.
#[test]
fn only_the_folders_of_the_test_are_deleted_and_without_a_question() {
    let mut deletes = commands();
    deletes.retain(|command| command.contains("rm "));
    let folders = ["voco-recordings", "voco-wenet", "voco-rs"];
    assert_eq!(deletes, folders.map(|name| format!("rm -rf ~/{name}")));
}

#[test]
fn the_program_takes_the_options_of_the_guide() {
    let mut runs = commands();
    runs.retain(|command| command.starts_with("cargo run"));
    let options = runs.iter().map(|command| {
        let (_, options) = command.split_once(" -- ").unwrap_or_default();
        options
    });
    let options: Vec<_> = options.collect();
    assert_eq!(
        options,
        ["", "--save ~/voco-recordings", "--from ~/voco-recordings"]
    );
    for options in options {
        let arguments = options.split_whitespace().map(OsString::from);
        assert!(Options::parse(arguments).is_some(), "{options}");
    }
}
