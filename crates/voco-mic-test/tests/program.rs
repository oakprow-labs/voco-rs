//! The built program when nobody reads what it writes. It needs no microphone and no model for that.
#![cfg(feature = "microphone")]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::io::{PipeWriter, pipe};
use std::process::Command;

use common::Scratch;

fn program() -> Command {
    Command::new(env!("CARGO_BIN_EXE_voco-mic-test"))
}

/// An output whose reader is gone.
fn closed() -> PipeWriter {
    let (_, writer) = pipe().unwrap();
    writer
}

#[test]
fn a_closed_output_is_an_error_and_not_a_panic() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("quiet-01.wav"), "").unwrap();
    let mut program = program();
    program.arg("--model").arg(&scratch.0);
    program.arg("--from").arg(&scratch.0);
    let run = program.stdout(closed()).output().unwrap();
    let error = String::from_utf8(run.stderr).unwrap();
    assert_eq!(run.status.code(), Some(1), "{error}");
    assert!(error.starts_with("\nThe terminal failed: "), "{error}");
}

#[test]
fn an_error_that_nobody_can_read_is_no_panic_either() {
    let mut program = program();
    let status = program.arg("--loud").stderr(closed()).status().unwrap();
    assert_eq!(status.code(), Some(1));
}
