//! The built `voco-fetch` when it cannot get any clip.
#![cfg(feature = "fetch")]
#![allow(clippy::expect_used)]

mod common;

use std::fs;
use std::io;
use std::process::Command;

use common::TempDir;
use voco_testdata::{Cache, Manifest};

/// The program, with a cache that has a folder where the file of each clip belongs. That makes
/// each clip fail before a server is asked, so no network is needed.
fn program(cache: &TempDir) -> Command {
    let (paths, manifest) = (Cache::new(cache.path()), bundled());
    for dataset in manifest.datasets() {
        for clip in &dataset.clips {
            fs::create_dir_all(paths.clip_path(dataset, clip)).expect("a folder");
        }
    }
    let mut program = Command::new(env!("CARGO_BIN_EXE_voco-fetch"));
    program.arg(cache.path());
    program
}

fn bundled() -> Manifest {
    Manifest::bundled().expect("the bundled manifest")
}

#[test]
fn each_clip_that_fails_is_named_and_the_exit_code_is_1() {
    let cache = TempDir::new();
    let run = program(&cache).output().expect("it runs");
    let error = String::from_utf8(run.stderr).expect("text");
    assert_eq!(run.status.code(), Some(1), "{error}");
    assert!(run.stdout.is_empty());

    let mut lines = error.lines();
    let manifest = bundled();
    let clips = manifest.datasets().iter().flat_map(|set| &set.clips);
    let count = clips.clone().count();
    for clip in clips {
        let line = lines.next().unwrap_or_default();
        let named = line.starts_with(&format!("voco-fetch: {}: ", clip.id));
        assert!(named, "{} is not named in {line:?}", clip.id);
    }
    let last =
        format!("voco-fetch: {count} of {count} clips failed. Run it again to ask only for those");
    assert_eq!(lines.collect::<Vec<_>>(), [last]);
}

#[test]
fn a_closed_error_output_is_no_panic() {
    let cache = TempDir::new();
    let (_, closed) = io::pipe().expect("a pipe");
    let status = program(&cache).stderr(closed).status().expect("it runs");
    assert_eq!(status.code(), Some(1));
}
