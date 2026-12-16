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

pub const FLAC_BLOCK: usize = 4096;

struct Bits {
    bytes: Vec<u8>,
    acc: u64,
    len: u32,
}

impl Bits {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            acc: 0,
            len: 0,
        }
    }

    fn put(&mut self, value: u64, width: u32) {
        for i in (0..width).rev() {
            self.acc = (self.acc << 1) | ((value >> i) & 1);
            self.len += 1;
            if self.len == 8 {
                self.bytes.push(self.acc as u8);
                self.acc = 0;
                self.len = 0;
            }
        }
    }

    fn align(&mut self) {
        while self.len != 0 {
            self.put(0, 1);
        }
    }
}

fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |mut crc, &b| {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
        crc
    })
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |mut crc, &b| {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
        crc
    })
}

pub fn flac_verbatim(sample_rate: u32, channels: u32, bits: u32, samples: &[i32]) -> Vec<u8> {
    let frames_total = samples.len() / channels as usize;
    let mut out = b"fLaC".to_vec();
    let mut info = Bits::new();
    info.put(1, 1);
    info.put(0, 7);
    info.put(34, 24);
    info.put(FLAC_BLOCK as u64, 16);
    info.put(FLAC_BLOCK as u64, 16);
    info.put(0, 24);
    info.put(0, 24);
    info.put(u64::from(sample_rate), 20);
    info.put(u64::from(channels - 1), 3);
    info.put(u64::from(bits - 1), 5);
    info.put(frames_total as u64, 36);
    info.put(0, 64);
    info.put(0, 64);
    out.extend(info.bytes);
    let size_code = match bits {
        8 => 1,
        16 => 4,
        24 => 6,
        _ => 0,
    };
    for (index, block) in samples.chunks(FLAC_BLOCK * channels as usize).enumerate() {
        let per_channel = block.len() / channels as usize;
        let mut frame = Bits::new();
        frame.put(0xFFF8, 16);
        frame.put(7, 4);
        frame.put(0, 4);
        frame.put(u64::from(channels - 1), 4);
        frame.put(size_code, 3);
        frame.put(0, 1);
        assert!(index < 128, "frame number must fit one byte");
        frame.put(index as u64, 8);
        frame.put(per_channel as u64 - 1, 16);
        let crc = crc8(&frame.bytes);
        frame.put(u64::from(crc), 8);
        for channel in 0..channels as usize {
            frame.put(0, 1);
            frame.put(1, 6);
            frame.put(0, 1);
            for i in 0..per_channel {
                let sample = block[i * channels as usize + channel];
                frame.put(sample as u64 & ((1u64 << bits) - 1), bits);
            }
        }
        frame.align();
        let crc = crc16(&frame.bytes);
        frame.put(u64::from(crc), 16);
        out.extend(frame.bytes);
    }
    out
}

pub fn archive_clip_toml(
    id: &str,
    path: &str,
    sha256: &str,
    url: &str,
    member: &str,
    prefix_bytes: u64,
) -> String {
    format!(
        r#"
[[dataset.clip]]
id = "{id}"
path = "{path}"
url = "{url}"
member = "{member}"
prefix_bytes = {prefix_bytes}
sha256 = "{sha256}"
sample_rate = 16000
"#
    )
}
