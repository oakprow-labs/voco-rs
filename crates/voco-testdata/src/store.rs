use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    Audio, Cache, Clip, Dataset, Error, LicenseAllowList, Manifest, Segment, read_audio, sha256_hex,
};

pub trait Fetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoFetcher;

impl Fetcher for NoFetcher {
    fn fetch(&self, _dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        Err(Error::Fetch(format!("offline: {} is not cached", clip.id)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CacheOutcome {
    Hit,
    Fetched,
    Refetched,
}

impl fmt::Display for CacheOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hit => "hit",
            Self::Fetched => "fetched",
            Self::Refetched => "refetched",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FetchEntry {
    pub clip: String,
    pub path: PathBuf,
    pub outcome: CacheOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct FetchReport {
    pub entries: Vec<FetchEntry>,
}

impl fmt::Display for FetchReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for entry in &self.entries {
            writeln!(
                f,
                "{} {} {}",
                entry.outcome,
                entry.clip,
                entry.path.display()
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LoadedClip {
    pub clip: String,
    pub dataset: String,
    pub license: String,
    pub attribution: String,
    pub audio: Audio,
    pub segments: Vec<Segment>,
}

pub struct Store<F> {
    manifest: Manifest,
    cache: Cache,
    allowed: LicenseAllowList,
    fetcher: F,
}

impl<F: Fetcher> Store<F> {
    pub fn new(manifest: Manifest, cache: Cache, allowed: LicenseAllowList, fetcher: F) -> Self {
        Self {
            manifest,
            cache,
            allowed,
            fetcher,
        }
    }

    pub fn ensure(&self, clip: &str) -> Result<FetchEntry, Error> {
        let (dataset, clip) = self
            .manifest
            .clip(clip)
            .ok_or_else(|| Error::UnknownClip(clip.into()))?;
        self.allowed.check(&dataset.id, &dataset.license)?;
        let path = self.cache.clip_path(dataset, clip);
        let existed = path.exists();
        if existed && sha256_hex(&std::fs::read(&path)?) == clip.sha256 {
            return Ok(entry(clip, path, CacheOutcome::Hit));
        }
        let bytes = self.fetcher.fetch(dataset, clip)?;
        let actual = sha256_hex(&bytes);
        if actual != clip.sha256 {
            return Err(Error::ChecksumMismatch {
                clip: clip.id.clone(),
                expected: clip.sha256.clone(),
                actual,
            });
        }
        write_atomically(&path, &bytes)?;
        let outcome = if existed {
            CacheOutcome::Refetched
        } else {
            CacheOutcome::Fetched
        };
        Ok(entry(clip, path, outcome))
    }

    pub fn ensure_all(&self) -> Result<FetchReport, Error> {
        self.manifest.check_licenses(&self.allowed)?;
        let entries = self
            .manifest
            .datasets()
            .iter()
            .flat_map(|dataset| &dataset.clips)
            .map(|clip| self.ensure(&clip.id))
            .collect::<Result<_, _>>()?;
        Ok(FetchReport { entries })
    }

    pub fn load(&self, clip: &str) -> Result<LoadedClip, Error> {
        let entry = self.ensure(clip)?;
        let (dataset, clip) = self
            .manifest
            .clip(&entry.clip)
            .ok_or_else(|| Error::UnknownClip(entry.clip.clone()))?;
        let audio = read_audio(&std::fs::read(&entry.path)?)?;
        if audio.sample_rate != clip.sample_rate {
            return Err(Error::InvalidWav(format!(
                "clip {}: manifest says {} Hz, file has {} Hz",
                clip.id, clip.sample_rate, audio.sample_rate
            )));
        }
        Ok(LoadedClip {
            clip: clip.id.clone(),
            dataset: dataset.id.clone(),
            license: dataset.license.clone(),
            attribution: dataset.attribution.clone(),
            audio,
            segments: clip.segments.clone(),
        })
    }
}

fn entry(clip: &Clip, path: PathBuf, outcome: CacheOutcome) -> FetchEntry {
    FetchEntry {
        clip: clip.id.clone(),
        path,
        outcome,
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut partial = path.as_os_str().to_owned();
    partial.push(format!(
        ".{}.{}.part",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let partial = PathBuf::from(partial);
    let written = std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&partial);
        return Err(error.into());
    }
    Ok(())
}
