#![allow(clippy::expect_used)]

use voco_testdata::{LicenseAllowList, Manifest};

const AVOIDED_IDS: &[&str] = &[
    "esc50",
    "demand",
    "peoples-speech",
    "common-voice",
    "switchboard",
    "fisher",
    "swda",
];

fn bundled() -> Manifest {
    Manifest::bundled().expect("bundled manifest parses")
}

#[test]
fn lists_the_datasets_the_spec_names_for_use() {
    let m = bundled();
    let ids: Vec<_> = m.datasets().iter().map(|d| d.id.as_str()).collect();
    for want in ["librispeech", "ljspeech", "musan", "ami"] {
        assert!(ids.contains(&want), "missing {want}; have {ids:?}");
    }
    assert!(ids.contains(&"vctk") || ids.contains(&"libritts"));
}

#[test]
fn every_licence_is_on_the_allow_list() {
    assert_eq!(
        bundled().check_licenses(&LicenseAllowList::default()),
        Ok(())
    );
}

#[test]
fn no_avoided_dataset_appears() {
    for d in bundled().datasets() {
        assert!(!AVOIDED_IDS.contains(&d.id.as_str()), "{}", d.id);
    }
}

#[test]
fn every_dataset_has_licence_and_source_urls_and_attribution() {
    for d in bundled().datasets() {
        assert!(d.license_url.starts_with("https://"), "{}", d.id);
        assert!(d.source_url.starts_with("https://"), "{}", d.id);
        assert!(!d.attribution.is_empty(), "{}", d.id);
        assert!(!d.clips.is_empty(), "{} has no pinned clips", d.id);
    }
}

#[test]
fn clips_carry_labelled_speech_for_the_vad_sets() {
    let m = bundled();
    let has_speech = m
        .datasets()
        .iter()
        .flat_map(|d| &d.clips)
        .any(|c| !c.segments.is_empty());
    assert!(has_speech);
}
