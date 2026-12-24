//! The commands of the guide. Its reader pastes them without reading code, so they must do no more
//! than the guide says.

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
fn only_the_two_folders_of_the_test_are_deleted_and_without_a_question() {
    let mut deletes = commands();
    deletes.retain(|command| command.contains("rm "));
    assert_eq!(deletes, ["rm -rf ~/voco-wenet", "rm -rf ~/voco-rs"]);
}
