use std::fmt::Write;
use std::path::Path;

use sha2::{Digest, Sha256};
use voco_core::Error;

/// Which weights of the model to use. Both transcribe about equally well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WenetModel {
    /// The weights as trained, in 32-bit floats: a 145 MB file.
    #[default]
    Fp32,
    /// Weights rounded to 8 bits: a 50 MB file, and about half the memory.
    Int8,
}

impl WenetModel {
    /// The files this model needs, all in one directory. This crate never downloads them.
    pub const fn files(self) -> &'static [ModelFile] {
        self.network_and_tokens()
    }

    const fn network_and_tokens(self) -> &'static [ModelFile; 2] {
        match self {
            Self::Fp32 => &[FP32, TOKENS],
            Self::Int8 => &[INT8, TOKENS],
        }
    }

    /// Reads the files from `dir`: the network, and the text of the token table.
    pub(crate) fn read(self, dir: &Path) -> Result<(Vec<u8>, String), Error> {
        let [network, tokens] = self.network_and_tokens();
        let tokens = String::from_utf8(tokens.read(dir)?)
            .map_err(|_| Error::Backend("the token table is not UTF-8".into()))?;
        Ok((network.read(dir)?, tokens))
    }
}

/// One file of a [`WenetModel`], pinned to exact contents.
///
/// The model is WeNet's U2++ conformer for LibriSpeech, converted to ONNX. WeNet gives its
/// licence as [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The converted files state
/// none, see `docs/stt-wenet.md`. The credits are in `NOTICE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelFile {
    /// Its name in the model directory.
    pub name: &'static str,
    /// Where it can be downloaded, at a fixed revision.
    pub url: &'static str,
    /// Its size in bytes.
    pub size: u64,
    /// The SHA-256 digest of its contents, as lower-case hexadecimal digits.
    pub sha256: &'static str,
}

macro_rules! pinned {
    ($name:literal, $size:literal, $sha256:literal) => {
        ModelFile {
            name: $name,
            url: concat!(
                "https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech/resolve/",
                "1e15713049e0cdef7609db97861d87aab5dee117/",
                $name
            ),
            size: $size,
            sha256: $sha256,
        }
    };
}

const FP32: ModelFile = pinned!(
    "model-streaming.onnx",
    144_523_275,
    "91080996d7dcc89fafe698a141da4790f1946953c6f4310a80674a2f1813a0f9"
);
const INT8: ModelFile = pinned!(
    "model-streaming.int8.onnx",
    49_904_771,
    "82acbe5f501e3a89031ca6e9d17d2150e51db7e13c2ea7b98e74c1aa5a4ce3d5"
);
const TOKENS: ModelFile = pinned!(
    "tokens.txt",
    70_614,
    "21451919663c1c3baae07d770bce98a74733a984b3b12535b83835124e5c048b"
);

impl ModelFile {
    /// Reads the file from `dir`, and refuses it unless its contents are the pinned ones.
    pub(crate) fn read(&self, dir: &Path) -> Result<Vec<u8>, Error> {
        let path = dir.join(self.name);
        let refuse = |problem: String| {
            Error::Backend(format!(
                "{} {problem}; it should be {} with SHA-256 {}",
                path.display(),
                self.url,
                self.sha256
            ))
        };
        let unreadable = |e: std::io::Error| refuse(format!("cannot be read ({e})"));
        let size = std::fs::metadata(&path).map_err(unreadable)?.len();
        if size != self.size {
            return Err(refuse(format!("has {size} bytes, not {}", self.size)));
        }
        let contents = std::fs::read(&path).map_err(unreadable)?;
        let found = sha256(&contents);
        if found != self.sha256 {
            return Err(refuse(format!("has SHA-256 {found}")));
        }
        Ok(contents)
    }
}

fn sha256(contents: &[u8]) -> String {
    let mut digits = String::new();
    for byte in Sha256::digest(contents) {
        _ = write!(digits, "{byte:02x}");
    }
    digits
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const ABC: ModelFile = ModelFile {
        name: "abc.txt",
        url: "https://example.com/abc.txt",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    /// A directory of its own for each test, removed when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new(test: &str) -> Self {
            let name = format!("voco-stt-wenet-{test}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).expect("a directory");
            Self(dir)
        }

        fn with(self, contents: &[u8]) -> Self {
            std::fs::write(self.0.join(ABC.name), contents).expect("a file");
            self
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn refusal(dir: &Dir) -> String {
        let text = ABC.read(&dir.0).expect_err("a refusal").to_string();
        for part in [
            dir.0.join(ABC.name).to_str(),
            Some(ABC.url),
            Some(ABC.sha256),
        ] {
            let part = part.expect("UTF-8");
            assert!(text.contains(part), "{text} does not name {part}");
        }
        text
    }

    #[test]
    fn the_right_contents_are_read() {
        let dir = Dir::new("right").with(b"abc");
        assert_eq!(ABC.read(&dir.0), Ok(b"abc".to_vec()));
    }

    #[test]
    fn a_missing_file_is_refused() {
        assert!(refusal(&Dir::new("missing")).contains("cannot be read"));
    }

    #[test]
    fn a_file_of_the_wrong_size_is_refused() {
        for (test, contents) in [
            ("truncated", &b"ab"[..]),
            ("longer", b"abcd"),
            ("empty", b""),
        ] {
            let text = refusal(&Dir::new(test).with(contents));
            assert!(text.contains(&format!("has {} bytes, not 3", contents.len())));
        }
    }

    #[test]
    fn other_contents_of_the_same_size_are_refused() {
        let text = refusal(&Dir::new("changed").with(b"abd"));
        assert!(text.contains("has SHA-256 a52d159f"), "{text}");
    }
}
