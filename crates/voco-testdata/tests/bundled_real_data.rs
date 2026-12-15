#![allow(clippy::expect_used)]

use voco_testdata::Manifest;

const GATE: &str = "VOCO_REAL_DATA";

fn enabled() -> bool {
    let on = std::env::var_os(GATE).is_some();
    if !on {
        eprintln!("skipped: needs the pinned real-data clips; set {GATE}=1 to run");
    }
    on
}

fn bundled() -> Manifest {
    Manifest::bundled().expect("bundled manifest parses")
}

#[test]
fn lists_the_datasets_the_spec_names_for_use() {
    if !enabled() {
        return;
    }
    let m = bundled();
    let ids: Vec<_> = m.datasets().iter().map(|d| d.id.as_str()).collect();
    for want in ["librispeech", "ljspeech", "musan", "ami"] {
        assert!(ids.contains(&want), "missing {want}; have {ids:?}");
    }
    assert!(ids.contains(&"vctk") || ids.contains(&"libritts"));
}

#[test]
fn clips_carry_labelled_speech_for_the_vad_sets() {
    if !enabled() {
        return;
    }
    let m = bundled();
    let has_speech = m
        .datasets()
        .iter()
        .flat_map(|d| &d.clips)
        .any(|c| !c.segments.is_empty());
    assert!(has_speech);
}
