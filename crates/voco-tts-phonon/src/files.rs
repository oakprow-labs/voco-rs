use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::path::Path;

use sha2::{Digest, Sha256};
use voco_core::Error;

#[cfg(test)]
mod tests;

/// The first revision of the model repository that holds its licence file.
const SOURCE: &str =
    "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026";

pub(crate) struct ModelFile {
    pub(crate) name: &'static str,
    pub(crate) sha256: &'static str,
}

pub(crate) const WEIGHTS: ModelFile = ModelFile {
    name: "model.q8.gguf",
    sha256: "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae",
};
pub(crate) const CONFIG: ModelFile = ModelFile {
    name: "config.json",
    sha256: "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85",
};
pub(crate) const TOKENIZER: ModelFile = ModelFile {
    name: "tokenizer.json",
    sha256: "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936",
};
pub(crate) const VOICE: ModelFile = ModelFile {
    name: "default-voice.safetensors",
    sha256: "dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a",
};
pub(crate) const MODEL_FILES: [ModelFile; 4] = [WEIGHTS, CONFIG, TOKENIZER, VOICE];

/// Checks that `dir` holds exactly the bytes that were pinned, and names every file that is
/// missing or different. The hash also keeps out the other Phonon models, whose licence does
/// not allow commercial use.
pub(crate) fn check(dir: &Path, files: &[ModelFile]) -> Result<(), Error> {
    let faults: Vec<_> = files.iter().filter_map(|file| fault(dir, file)).collect();
    if faults.is_empty() {
        return Ok(());
    }
    Err(Error::Backend(faults.join("; ")))
}

fn fault(dir: &Path, file: &ModelFile) -> Option<String> {
    let path = dir.join(file.name);
    let what = match sha256(&path) {
        Ok(found) if found == file.sha256 => return None,
        Ok(found) => format!("is not the pinned file (its sha256 is {found})"),
        Err(e) if e.kind() == ErrorKind::NotFound => "is missing".into(),
        Err(e) => return Some(format!("cannot read {}: {e}", path.display())),
    };
    Some(format!(
        "{} {what}: get {SOURCE}/{} with sha256 {}",
        path.display(),
        file.name,
        file.sha256
    ))
}

fn sha256(path: &Path) -> io::Result<String> {
    // A pipe or a device may never end.
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut file = BufReader::with_capacity(64 * 1024, File::open(path)?);
    let mut hash = Sha256::new();
    loop {
        let bytes = file.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        hash.update(bytes);
        let read = bytes.len();
        file.consume(read);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
