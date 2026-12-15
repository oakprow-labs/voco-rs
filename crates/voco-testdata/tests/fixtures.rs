mod common;

use std::path::PathBuf;

use common::*;
use voco_testdata::{Manifest, sha256_hex, synthesize};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn checked_in_clip_is_exactly_what_the_generator_produces() {
    let on_disk = std::fs::read(fixtures().join("tone-bursts-16k.wav")).expect("fixture exists");
    assert_eq!(on_disk, fixture_wav());
}

#[test]
fn fixture_manifest_matches_the_file_and_the_generator_segments() {
    let text = std::fs::read_to_string(fixtures().join("manifest.toml")).expect("manifest exists");
    let manifest = Manifest::parse(&text).expect("parses");
    let (dataset, clip) = manifest.clip("tone-bursts-16k").expect("clip");
    assert_eq!(dataset.license, "CC0-1.0");
    assert_eq!(clip.sha256, sha256_hex(&fixture_wav()));
    assert_eq!(
        clip.segments,
        synthesize(&fixture_spec()).expect("synth").segments
    );
}

#[test]
fn checked_in_hiss_is_exactly_what_the_generator_produces() {
    let on_disk = std::fs::read(fixtures().join("hiss-16k.wav")).expect("fixture exists");
    assert_eq!(on_disk, hiss_wav());
}

#[test]
fn hiss_is_labelled_as_containing_no_speech() {
    let text = std::fs::read_to_string(fixtures().join("manifest.toml")).expect("manifest exists");
    let manifest = Manifest::parse(&text).expect("parses");
    let (_, clip) = manifest.clip("hiss-16k").expect("clip");
    assert_eq!(clip.sha256, sha256_hex(&hiss_wav()));
    assert!(clip.segments.is_empty());
    assert!(synthesize(&hiss_spec()).expect("synth").segments.is_empty());
}

#[test]
fn fixtures_are_tiny() {
    let total: u64 = std::fs::read_dir(fixtures())
        .expect("dir")
        .map(|e| e.expect("entry").metadata().expect("meta").len())
        .sum();
    assert!(total <= 200_000, "fixtures are {total} bytes");
}
