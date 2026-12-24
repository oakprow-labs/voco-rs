//! Checks the memory limit that `.cargo/mutants.toml` puts on the tests of a mutation run. Without
//! it, one mutant that allocates without end takes the whole nightly runner down.

#![allow(clippy::unwrap_used)]

use std::process::Command;

const MUTANTS_TOML: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../.cargo/mutants.toml");

/// The value after `--config` in `additional_cargo_args`.
fn cargo_config() -> String {
    let file = std::fs::read_to_string(MUTANTS_TOML).unwrap();
    let mut lines = file.lines().map(str::trim);
    assert!(lines.any(|line| line == "additional_cargo_args = ["));
    assert_eq!(lines.next(), Some(r#""--config","#));
    let config = lines.next().and_then(|line| line.strip_prefix("'''"));
    config.unwrap().strip_suffix("''',").unwrap().into()
}

/// The file itself goes to cargo too, which refuses it when it is no longer valid TOML.
/// Cargo also refuses a float, although cargo-mutants allows one in this file.
#[test]
fn cargo_accepts_the_config() {
    let cargo = Command::new(env!("CARGO"))
        .args(["locate-project", "--config", MUTANTS_TOML])
        .args(["--config", &cargo_config()])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&cargo.stderr);
    assert!(cargo.status.success(), "{errors}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_runner_limits_the_memory_of_what_it_starts() {
    let config = cargo_config();
    let runner = config
        .strip_prefix(r#"target.'cfg(target_os = "linux")'.runner = ["prlimit", ""#)
        .and_then(|config| config.strip_suffix(r#""]"#))
        .unwrap();
    let limits = Command::new("prlimit")
        .args([runner, "cat", "/proc/self/limits"])
        .output();
    let limits = match limits {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipped: prlimit is missing");
            return;
        }
        limits => String::from_utf8(limits.unwrap().stdout).unwrap(),
    };
    let data = limits.lines().find_map(|l| l.strip_prefix("Max data size"));
    let data = data.unwrap().split_whitespace().next().unwrap();
    assert_eq!(runner, format!("--data={data}"));
    assert_ne!(data, "unlimited");
}
