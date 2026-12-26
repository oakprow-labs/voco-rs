#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use voco_core::Error;
use voco_tts_phonon::{PhononOptions, PhononTts};

fn refusal(options: PhononOptions) -> Error {
    let nowhere = std::env::temp_dir().join("voco-phonon-no-such-directory");
    match PhononTts::open(nowhere, options) {
        Err(error) => error,
        Ok(_) => panic!("opened a directory that does not exist"),
    }
}

#[test]
fn opening_without_the_model_names_every_file_to_get() {
    let Error::Backend(text) = refusal(PhononOptions::default()) else {
        panic!("not a backend error");
    };
    let source = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026";
    for (name, sha256) in [
        (
            "model.q8.gguf",
            "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae",
        ),
        (
            "config.json",
            "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85",
        ),
        (
            "tokenizer.json",
            "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936",
        ),
        (
            "default-voice.safetensors",
            "dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a",
        ),
    ] {
        assert!(text.contains(&format!("{source}/{name}")), "{text}");
        assert!(text.contains(sha256), "{text}");
    }
}

#[test]
fn a_temperature_below_zero_or_not_finite_is_refused() {
    for bad in [-f32::MIN_POSITIVE, -1.0, f32::NAN, f32::INFINITY] {
        let error = refusal(PhononOptions::default().with_temperature(bad));
        assert!(matches!(error, Error::Unsupported(_)), "{bad}: {error}");
    }
}

#[test]
fn a_temperature_of_zero_or_more_is_accepted() {
    for good in [0.0, 0.3, 1.0] {
        let error = refusal(PhononOptions::default().with_temperature(good));
        assert!(matches!(error, Error::Backend(_)), "{good}: {error}");
    }
}

#[cfg(unix)]
mod not_regular {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    /// A new directory of the test's own in the target directory.
    fn directory(test: &str) -> PathBuf {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("voco-phonon-{test}"));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn check_refusal(directory: PathBuf) {
        let config = directory.join("config.json");
        let (sender, opened) = channel();
        let model = directory.clone();
        std::thread::spawn(move || {
            let result = PhononTts::open(model, PhononOptions::default());
            sender.send(result.err())
        });
        let error = opened.recv_timeout(Duration::from_secs(10));
        let Some(Error::Backend(text)) = error.expect("it still reads the file") else {
            panic!("not a backend error");
        };
        let expected = format!("cannot read {}: not a regular file", config.display());
        assert!(text.contains(&expected), "{text}");
        // Nothing else that reads the target directory should meet such a file.
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_model_file_that_never_ends_is_refused() {
        let directory = directory("endless");
        symlink("/dev/zero", directory.join("config.json")).unwrap();
        check_refusal(directory);
    }

    #[test]
    fn a_model_file_that_is_a_pipe_is_refused() {
        let directory = directory("pipe");
        let made = Command::new("mkfifo")
            .arg(directory.join("config.json"))
            .status();
        assert!(made.unwrap().success());
        check_refusal(directory);
    }
}
