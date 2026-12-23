//! Cargo turns a feature on for everyone as soon as one crate in the build asks for it. Some
//! features of the speech crates would add native code, downloads or licences we have not
//! checked, so this pins the ones that are on across the whole workspace.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// The enabled features of every version of every crate, by name, over all targets.
fn crates() -> BTreeMap<String, BTreeSet<Vec<String>>> {
    let tree = Command::new(env!("CARGO"))
        .args(["tree", "--workspace", "--all-features", "--locked"])
        .args(["--target", "all"])
        .args(["--prefix", "none", "--format", "{p}|{f}"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        tree.status.success(),
        "{}",
        String::from_utf8_lossy(&tree.stderr)
    );
    let mut crates = BTreeMap::<_, BTreeSet<_>>::new();
    for line in String::from_utf8(tree.stdout).unwrap().lines() {
        let Some((package, features)) = line.trim_end_matches(" (*)").split_once('|') else {
            continue;
        };
        let name = package.split(' ').next().unwrap();
        let features = features.split(',').filter(|f| !f.is_empty());
        let features = features.map(Into::into).collect();
        crates.entry(name.into()).or_default().insert(features);
    }
    crates
}

#[test]
fn the_speech_crates_have_no_feature_we_did_not_check() {
    let crates = crates();
    let expected: [(&str, &[&str]); 5] = [
        // Not `hub` (downloads), `audio` (more decoders), `kai` or a GPU backend.
        ("ptts", &["hf"]),
        // Not `kai`, which compiles C and assembly.
        ("xn", &["default"]),
        // Not `cpp`, which compiles C++.
        ("esaxx-rs", &[]),
        ("tokenizers", &["fancy-regex"]),
        ("ebur128", &[]),
    ];
    for (name, features) in expected {
        let found = crates.get(name).unwrap_or_else(|| panic!("no {name}"));
        for found in found {
            assert_eq!(found, features, "{name}");
        }
    }
    for name in ["hf-hub", "symphonia"] {
        assert!(!crates.contains_key(name), "{name} is in the build");
    }
}
