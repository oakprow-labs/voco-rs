mod common;

use common::*;
use voco_testdata::{Error, LicenseAllowList, Manifest, SegmentLabel};

const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn one_clip(path: &str, sha: &str) -> String {
    manifest_text(&dataset_toml("d", "CC0-1.0", &clip_toml("c", path, sha)))
}

fn invalid(text: &str) -> bool {
    matches!(
        Manifest::parse(text),
        Err(Error::InvalidManifest { .. } | Error::InvalidPath(_))
    )
}

#[test]
fn parses_dataset_clip_and_segments() {
    let m = good_manifest();
    let (dataset, clip) = m.clip("burst-a").expect("clip");
    assert_eq!(dataset.id, "synthetic");
    assert_eq!(dataset.license, "CC0-1.0");
    assert_eq!(dataset.repo, "example/synthetic");
    assert_eq!(dataset.revision, "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(dataset.attribution, "Generated for tests");
    assert_eq!(
        dataset.license_url,
        "https://creativecommons.org/publicdomain/zero/1.0/"
    );
    assert_eq!(dataset.source_url, "https://example.org/synthetic");
    assert_eq!(clip.path, "clips/a.wav");
    assert_eq!(clip.sample_rate, 16_000);
    assert_eq!(clip.sha256, sha256_of_fixture());
    assert_eq!(clip.segments.len(), 2);
    assert_eq!(clip.segments[0].label, SegmentLabel::Speech);
    assert_eq!(clip.segments[0].start, ms(500));
    assert_eq!(clip.segments[1].end, ms(2600));
}

fn sha256_of_fixture() -> String {
    voco_testdata::sha256_hex(&fixture_wav())
}

#[test]
fn unknown_clip_is_none_and_datasets_are_listed() {
    let m = good_manifest();
    assert!(m.clip("nope").is_none());
    assert_eq!(m.datasets().len(), 1);
}

#[test]
fn an_empty_manifest_is_valid() {
    assert!(
        Manifest::parse("schema = 1\n")
            .expect("parses")
            .datasets()
            .is_empty()
    );
}

#[test]
fn unsupported_or_missing_schema_is_refused() {
    assert!(invalid("schema = 2\n"));
    assert!(invalid("schema = 0\n"));
    assert!(invalid(&good_manifest_text().replacen(
        "schema = 1\n",
        "",
        1
    )));
}

#[test]
fn checksum_must_be_64_lowercase_hex_digits() {
    assert!(Manifest::parse(&one_clip("a.wav", SHA)).is_ok());
    assert!(invalid(&one_clip("a.wav", &SHA[..63])));
    assert!(invalid(&one_clip("a.wav", &format!("{SHA}0"))));
    assert!(invalid(&one_clip("a.wav", &SHA.to_uppercase())));
    assert!(invalid(&one_clip("a.wav", &SHA.replacen('b', "g", 1))));
}

#[test]
fn clip_paths_cannot_leave_the_cache() {
    assert!(Manifest::parse(&one_clip("sub/dir/a.wav", SHA)).is_ok());
    for bad in [
        "../a.wav",
        "sub/../../a.wav",
        "/etc/passwd",
        "a/./b.wav",
        "",
        "a\\\\b.wav",
    ] {
        assert!(invalid(&one_clip(bad, SHA)), "{bad:?}");
    }
}

#[test]
fn clip_ids_are_unique_across_the_manifest() {
    let a = dataset_toml("d1", "CC0-1.0", &clip_toml("same", "a.wav", SHA));
    let b = dataset_toml("d2", "CC0-1.0", &clip_toml("same", "b.wav", SHA));
    assert!(invalid(&manifest_text(&format!("{a}{b}"))));
}

#[test]
fn dataset_ids_are_unique() {
    let a = dataset_toml("d", "CC0-1.0", &clip_toml("c1", "a.wav", SHA));
    let b = dataset_toml("d", "CC0-1.0", &clip_toml("c2", "b.wav", SHA));
    assert!(invalid(&manifest_text(&format!("{a}{b}"))));
}

#[test]
fn segment_needs_start_strictly_before_end() {
    let with = |start: u64, end: u64| {
        manifest_text(&dataset_toml(
            "d",
            "CC0-1.0",
            &format!(
                "[[dataset.clip]]\nid = \"c\"\npath = \"a.wav\"\nsha256 = \"{SHA}\"\nsample_rate = 16000\n\
                 [[dataset.clip.segment]]\nlabel = \"speech\"\nstart_ms = {start}\nend_ms = {end}\n"
            ),
        ))
    };
    assert!(Manifest::parse(&with(100, 101)).is_ok());
    assert!(invalid(&with(100, 100)));
    assert!(invalid(&with(101, 100)));
}

#[test]
fn unknown_segment_label_is_refused() {
    let text = good_manifest_text().replacen("\"speech\"", "\"laughter\"", 1);
    assert!(invalid(&text));
}

#[test]
fn every_label_parses() {
    for (name, label) in [
        ("speech", SegmentLabel::Speech),
        ("noise", SegmentLabel::Noise),
        ("music", SegmentLabel::Music),
        ("overlap", SegmentLabel::Overlap),
    ] {
        let text = good_manifest_text().replacen("\"speech\"", &format!("\"{name}\""), 1);
        let m = Manifest::parse(&text).expect("parses");
        assert_eq!(m.clip("burst-a").expect("clip").1.segments[0].label, label);
    }
}

#[test]
fn revision_must_be_a_40_digit_commit_not_a_branch() {
    for bad in [
        "main",
        "",
        "0123456789abcdef",
        "0123456789ABCDEF0123456789ABCDEF01234567",
    ] {
        let text = good_manifest_text().replace("0123456789abcdef0123456789abcdef01234567", bad);
        assert!(invalid(&text), "{bad:?}");
    }
}

#[test]
fn required_dataset_fields_cannot_be_missing_or_blank() {
    for field in [
        "name",
        "license",
        "license_url",
        "source_url",
        "repo",
        "attribution",
    ] {
        let text: String = good_manifest_text()
            .lines()
            .filter(|l| !l.starts_with(&format!("{field} = ")))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(invalid(&text), "missing {field}");
    }
    assert!(invalid(
        &good_manifest_text().replace("Generated for tests", "")
    ));
}

#[test]
fn malformed_toml_is_an_error_not_a_panic() {
    assert!(invalid("schema = [1"));
    assert!(invalid(""));
}

#[test]
fn check_licenses_passes_and_names_the_offending_dataset() {
    let allow = LicenseAllowList::default();
    assert_eq!(good_manifest().check_licenses(&allow), Ok(()));

    let good = dataset_toml("ok", "CC-BY-4.0", &clip_toml("c1", "a.wav", SHA));
    let bad = dataset_toml("esc50", "CC-BY-NC-3.0", &clip_toml("c2", "b.wav", SHA));
    let m = Manifest::parse(&manifest_text(&format!("{good}{bad}"))).expect("parses");
    assert_eq!(
        m.check_licenses(&allow),
        Err(Error::LicenseNotAllowed {
            dataset: "esc50".into(),
            license: "CC-BY-NC-3.0".into()
        })
    );
}

#[test]
fn a_clip_may_name_its_own_source_url() {
    let text = manifest_text(&url_dataset_toml(
        "direct",
        &url_clip_toml("u", "a/b.wav", SHA, "https://example.org/files/b.wav"),
    ));
    let m = Manifest::parse(&text).expect("parses");
    let (dataset, clip) = m.clip("u").expect("clip");
    assert_eq!(clip.url.as_deref(), Some("https://example.org/files/b.wav"));
    assert_eq!(dataset.repo, "");
    assert_eq!(dataset.revision, "");
}

#[test]
fn a_clip_without_a_url_has_none() {
    let m = good_manifest();
    assert_eq!(m.clip("burst-a").expect("clip").1.url, None);
}

#[test]
fn a_hub_dataset_may_also_carry_direct_url_clips() {
    let text = manifest_text(&dataset_toml(
        "mixed",
        "CC0-1.0",
        &format!(
            "{}{}",
            clip_toml("hub", "a.wav", SHA),
            url_clip_toml("direct", "b.wav", SHA, "https://example.org/b.wav")
        ),
    ));
    let m = Manifest::parse(&text).expect("parses");
    assert_eq!(m.clip("hub").expect("hub").1.url, None);
    assert!(m.clip("direct").expect("direct").1.url.is_some());
}

#[test]
fn without_repo_and_revision_every_clip_needs_a_url() {
    let text = manifest_text(&url_dataset_toml(
        "direct",
        &format!(
            "{}{}",
            url_clip_toml("u", "a.wav", SHA, "https://example.org/a.wav"),
            clip_toml("no-url", "b.wav", SHA)
        ),
    ));
    assert!(invalid(&text));
}

#[test]
fn repo_and_revision_come_together_or_not_at_all() {
    let clips = url_clip_toml("u", "a.wav", SHA, "https://example.org/a.wav");
    let only_repo = url_dataset_toml("d", &clips)
        .replace("attribution =", "repo = \"example/d\"\nattribution =");
    let only_revision = url_dataset_toml("d", &clips).replace(
        "attribution =",
        "revision = \"0123456789abcdef0123456789abcdef01234567\"\nattribution =",
    );
    assert!(invalid(&manifest_text(&only_repo)));
    assert!(invalid(&manifest_text(&only_revision)));
}

#[test]
fn a_clip_url_must_be_absolute_and_not_blank() {
    for bad in ["", "  ", "files/a.wav", "/files/a.wav"] {
        let text = manifest_text(&url_dataset_toml(
            "d",
            &url_clip_toml("u", "a.wav", SHA, bad),
        ));
        assert!(invalid(&text), "{bad:?}");
    }
}

fn archive_manifest(member: &str, prefix_bytes: u64) -> String {
    manifest_text(&url_dataset_toml(
        "direct",
        &archive_clip_toml(
            "t",
            "a/b.wav",
            SHA,
            "https://example.org/set.tar.gz",
            member,
            prefix_bytes,
        ),
    ))
}

#[test]
fn an_archive_clip_names_its_member_and_prefix() {
    let m = Manifest::parse(&archive_manifest("./set/a/b.wav", 4096)).expect("parses");
    let (_, clip) = m.clip("t").expect("clip");
    let archive = clip.archive.as_ref().expect("archive member");
    assert_eq!(archive.path, "./set/a/b.wav");
    assert_eq!(archive.prefix_bytes, 4096);
    assert_eq!(clip.url.as_deref(), Some("https://example.org/set.tar.gz"));
}

#[test]
fn clips_without_a_member_have_no_archive() {
    assert_eq!(
        good_manifest().clip("burst-a").expect("clip").1.archive,
        None
    );
    let text = manifest_text(&url_dataset_toml(
        "direct",
        &url_clip_toml("u", "a/b.wav", SHA, "https://example.org/files/b.wav"),
    ));
    let m = Manifest::parse(&text).expect("parses");
    assert_eq!(m.clip("u").expect("clip").1.archive, None);
}

#[test]
fn member_and_prefix_bytes_come_together() {
    let text = archive_manifest("set/b.wav", 4096);
    assert!(invalid(&text.replace("prefix_bytes = 4096\n", "")));
    assert!(invalid(&text.replace("member = \"set/b.wav\"\n", "")));
}

#[test]
fn an_archive_member_needs_a_clip_url() {
    let text = manifest_text(&dataset_toml(
        "hub",
        "CC0-1.0",
        &clip_toml("c", "a.wav", SHA).replace(
            "sample_rate = 16000",
            "sample_rate = 16000\nmember = \"set/a.wav\"\nprefix_bytes = 4096",
        ),
    ));
    assert!(invalid(&text));
}

#[test]
fn prefix_bytes_must_be_at_least_one() {
    assert!(invalid(&archive_manifest("set/b.wav", 0)));
    let m = Manifest::parse(&archive_manifest("set/b.wav", 1)).expect("one byte parses");
    assert_eq!(
        m.clip("t")
            .expect("clip")
            .1
            .archive
            .as_ref()
            .map(|a| a.prefix_bytes),
        Some(1)
    );
}

#[test]
fn a_member_name_must_fit_a_tar_header() {
    assert!(invalid(&archive_manifest("", 4096)));
    assert!(invalid(&archive_manifest("   ", 4096)));
    assert!(invalid(&archive_manifest("set/\\u0000b.wav", 4096)));
    let longest = "m".repeat(256);
    assert!(Manifest::parse(&archive_manifest(&longest, 4096)).is_ok());
    assert!(invalid(&archive_manifest(&"m".repeat(257), 4096)));
}

#[test]
fn a_blank_member_name_is_refused_with_the_rule_in_the_message() {
    for name in ["", "   ", "\\t"] {
        let Err(Error::InvalidManifest { reason }) = Manifest::parse(&archive_manifest(name, 4096))
        else {
            panic!("member {name:?} should be refused");
        };
        assert!(
            reason.contains("must not be empty or only whitespace"),
            "{reason}"
        );
    }
}

#[test]
fn spaces_inside_a_member_name_are_kept() {
    let m = Manifest::parse(&archive_manifest("set/a b.wav", 4096)).expect("parses");
    let archive = m
        .clip("t")
        .expect("clip")
        .1
        .archive
        .as_ref()
        .expect("member");
    assert_eq!(archive.path, "set/a b.wav");
}
