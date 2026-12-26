use std::fs;
use std::path::PathBuf;

use voco_core::Error;

use super::{MODEL_FILES, ModelFile, check};

const ABC: ModelFile = ModelFile {
    name: "abc.bin",
    sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
};
const EMPTY: ModelFile = ModelFile {
    name: "empty.bin",
    sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
};
const FILES: [ModelFile; 2] = [ABC, EMPTY];

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("voco-phonon-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn with(self, name: &str, bytes: &[u8]) -> Self {
        fs::write(self.0.join(name), bytes).unwrap();
        self
    }

    fn refusal(&self) -> String {
        match check(&self.0, &FILES) {
            Err(Error::Backend(text)) => text,
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn the_right_files_pass_and_others_beside_them_are_ignored() {
    let dir = Dir::new("right")
        .with("abc.bin", b"abc")
        .with("empty.bin", b"")
        .with("model.safetensors", b"another model");
    assert_eq!(check(&dir.0, &FILES), Ok(()));
}

#[cfg(unix)]
#[test]
fn a_link_to_the_right_file_passes() {
    let dir = Dir::new("link")
        .with("elsewhere", b"abc")
        .with("empty.bin", b"");
    std::os::unix::fs::symlink("elsewhere", dir.0.join("abc.bin")).unwrap();
    assert_eq!(check(&dir.0, &FILES), Ok(()));
}

#[test]
fn a_missing_file_is_named_with_where_to_get_it_and_its_hash() {
    let text = Dir::new("missing").with("empty.bin", b"").refusal();
    assert!(text.contains("abc.bin is missing"), "{text}");
    let url = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/abc.bin";
    assert!(text.contains(url), "{text}");
    assert!(text.contains(ABC.sha256), "{text}");
    assert!(!text.contains("empty.bin"), "{text}");
}

#[test]
fn every_file_that_is_wrong_is_named_at_once() {
    let text = Dir::new("none").refusal();
    assert!(text.contains("abc.bin is missing"), "{text}");
    assert!(text.contains("empty.bin is missing"), "{text}");
}

#[test]
fn one_changed_byte_is_refused_with_both_hashes() {
    let text = Dir::new("changed")
        .with("abc.bin", b"abd")
        .with("empty.bin", b"")
        .refusal();
    assert!(text.contains("abc.bin is not the pinned file"), "{text}");
    assert!(text.contains(ABC.sha256), "{text}");
    let found = "a52d159f262b2c6ddb724a61840befc36eb30c88877a4030b65cbe86298449c9";
    assert!(text.contains(found), "{text}");
}

#[test]
fn a_hash_that_differs_only_at_its_end_is_refused() {
    let dir = Dir::new("end").with("abc.bin", b"abc");
    let other = ModelFile {
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ae",
        ..ABC
    };
    assert!(check(&dir.0, &[other]).is_err());
}

#[test]
fn a_file_that_cannot_be_read_is_refused() {
    let dir = Dir::new("unreadable").with("empty.bin", b"");
    fs::create_dir(dir.0.join("abc.bin")).unwrap();
    let text = dir.refusal();
    assert!(text.contains("cannot read"), "{text}");
    assert!(text.contains("abc.bin"), "{text}");
}

#[test]
fn the_four_model_files_are_pinned_by_full_hashes() {
    let names: Vec<_> = MODEL_FILES.iter().map(|file| file.name).collect();
    let expected = [
        "model.q8.gguf",
        "config.json",
        "tokenizer.json",
        "default-voice.safetensors",
    ];
    assert_eq!(names, expected);
    for file in MODEL_FILES {
        assert_eq!(file.sha256.len(), 64, "{}", file.name);
    }
}
