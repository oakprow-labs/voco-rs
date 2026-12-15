#![allow(dead_code, clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use voco_testdata::{
    Cache, Clip, Dataset, Error, Fetcher, LicenseAllowList, Manifest, Store, SynthSpec, sha256_hex,
    synthesize, write_wav,
};

pub const RATE: u32 = 16_000;

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

pub fn fixture_spec() -> SynthSpec {
    SynthSpec::new(RATE, ms(3000))
        .with_speech(ms(500), ms(1200))
        .with_speech(ms(1800), ms(2600))
        .with_seed(7)
}

pub fn hiss_spec() -> SynthSpec {
    SynthSpec::new(RATE, ms(1500))
        .with_noise_amplitude(0.1)
        .with_seed(11)
}

pub fn hiss_wav() -> Vec<u8> {
    let synth = synthesize(&hiss_spec()).expect("synthesize");
    write_wav(&synth.audio)
}

pub fn fixture_wav() -> Vec<u8> {
    let synth = synthesize(&fixture_spec()).expect("synthesize");
    write_wav(&synth.audio)
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "voco-testdata-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn clip_toml(id: &str, path: &str, sha256: &str) -> String {
    format!(
        r#"
[[dataset.clip]]
id = "{id}"
path = "{path}"
sha256 = "{sha256}"
sample_rate = 16000

[[dataset.clip.segment]]
label = "speech"
start_ms = 500
end_ms = 1200

[[dataset.clip.segment]]
label = "speech"
start_ms = 1800
end_ms = 2600
"#
    )
}

pub fn dataset_toml(id: &str, license: &str, clips: &str) -> String {
    format!(
        r#"
[[dataset]]
id = "{id}"
name = "Synthetic {id}"
license = "{license}"
license_url = "https://creativecommons.org/publicdomain/zero/1.0/"
source_url = "https://example.org/{id}"
repo = "example/{id}"
revision = "0123456789abcdef0123456789abcdef01234567"
attribution = "Generated for tests"
{clips}
"#
    )
}

pub fn manifest_text(body: &str) -> String {
    format!("schema = 1\n{body}")
}

pub fn good_manifest_text() -> String {
    manifest_text(&dataset_toml(
        "synthetic",
        "CC0-1.0",
        &clip_toml("burst-a", "clips/a.wav", &sha256_hex(&fixture_wav())),
    ))
}

pub fn good_manifest() -> Manifest {
    Manifest::parse(&good_manifest_text()).expect("good manifest parses")
}

pub struct FakeFetcher {
    pub files: HashMap<String, Vec<u8>>,
    pub calls: Cell<u32>,
    pub log: RefCell<Vec<String>>,
}

impl FakeFetcher {
    pub fn new(files: &[(&str, Vec<u8>)]) -> Self {
        Self {
            files: files
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
            calls: Cell::new(0),
            log: RefCell::new(Vec::new()),
        }
    }
}

impl Fetcher for FakeFetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        self.calls.set(self.calls.get() + 1);
        self.log.borrow_mut().push(format!(
            "{}@{}:{}",
            dataset.repo, dataset.revision, clip.path
        ));
        self.files
            .get(&clip.path)
            .cloned()
            .ok_or_else(|| Error::Fetch(format!("no such file {}", clip.path)))
    }
}

impl Fetcher for &FakeFetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        (**self).fetch(dataset, clip)
    }
}

pub fn store<'a>(dir: &TempDir, fetcher: &'a FakeFetcher) -> Store<&'a FakeFetcher> {
    Store::new(
        good_manifest(),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        fetcher,
    )
}

pub fn url_clip_toml(id: &str, path: &str, sha256: &str, url: &str) -> String {
    format!(
        r#"
[[dataset.clip]]
id = "{id}"
path = "{path}"
url = "{url}"
sha256 = "{sha256}"
sample_rate = 16000
"#
    )
}

pub fn url_dataset_toml(id: &str, clips: &str) -> String {
    format!(
        r#"
[[dataset]]
id = "{id}"
name = "Direct {id}"
license = "CC-BY-4.0"
license_url = "https://creativecommons.org/licenses/by/4.0/"
source_url = "https://example.org/{id}"
attribution = "Fetched from its original host for tests"
{clips}
"#
    )
}
