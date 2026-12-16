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
fn every_direct_clip_url_is_https() {
    for d in bundled().datasets() {
        for c in &d.clips {
            if let Some(url) = &c.url {
                assert!(url.starts_with("https://"), "{}: {url}", c.id);
            }
        }
    }
}

#[test]
fn every_clip_is_a_wav_or_flac_file() {
    for d in bundled().datasets() {
        for c in &d.clips {
            assert!(
                c.path.ends_with(".wav") || c.path.ends_with(".flac"),
                "{}: {}",
                c.id,
                c.path
            );
        }
    }
}

#[test]
fn noise_clips_carry_no_speech_label() {
    use voco_testdata::SegmentLabel;
    for c in bundled()
        .datasets()
        .iter()
        .filter(|d| d.id == "musan")
        .flat_map(|d| &d.clips)
    {
        assert!(!c.segments.is_empty(), "{}", c.id);
        assert!(
            c.segments.iter().all(|s| s.label == SegmentLabel::Noise),
            "{}",
            c.id
        );
    }
}

#[test]
fn archive_clips_come_only_from_openslr_over_https() {
    for d in bundled().datasets() {
        for c in d.clips.iter().filter(|c| c.archive.is_some()) {
            let url = c.url.as_deref().unwrap_or_default();
            assert!(
                url.starts_with("https://www.openslr.org/resources/"),
                "{}: {url}",
                c.id
            );
        }
    }
}
