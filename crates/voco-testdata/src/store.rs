use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{
    Audio, Cache, Clip, Dataset, Error, LicenseAllowList, Manifest, Segment, read_audio, sha256_hex,
};

/// Supplies a clip's bytes when they are not in the cache.
pub trait Fetcher {
    /// Returns the bytes of `clip`. The [`Store`] checks them against the clip's
    /// SHA-256 itself, so an implementation need not.
    ///
    /// # Errors
    ///
    /// An implementation reports failure as [`Error::Fetch`] (or another variant
    /// that fits).
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error>;
}

/// A [`Fetcher`] that never fetches, for offline use: it always fails with
/// [`Error::Fetch`], so only clips already in the cache can be used.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFetcher;

impl Fetcher for NoFetcher {
    fn fetch(&self, _dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        Err(Error::Fetch(format!("offline: {} is not cached", clip.id)))
    }
}

/// How a clip came to be in the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CacheOutcome {
    /// The cached file was present and matched the checksum; nothing was fetched.
    Hit,
    /// The clip was absent and has been fetched and stored.
    Fetched,
    /// A cached file was present but did not match the checksum (corrupt,
    /// truncated or empty), so it has been fetched and replaced.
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

/// The result of making sure one clip is cached.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FetchEntry {
    /// The clip's id.
    pub clip: String,
    /// Where the clip's file is in the cache.
    pub path: PathBuf,
    /// Whether the file was already there.
    pub outcome: CacheOutcome,
}

/// The result of making sure every clip of a manifest is cached. Its `Display`
/// prints one line per entry: outcome, clip id and path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct FetchReport {
    /// One entry per clip, in manifest order.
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

/// A decoded clip with its provenance and ground truth.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LoadedClip {
    /// The clip's id.
    pub clip: String,
    /// The id of the dataset the clip belongs to.
    pub dataset: String,
    /// The dataset's licence identifier.
    pub license: String,
    /// The dataset's credit line, to be shown wherever the clip is used.
    pub attribution: String,
    /// The decoded samples.
    pub audio: Audio,
    /// The clip's labelled stretches, from the manifest.
    pub segments: Vec<Segment>,
}

/// A manifest, a cache, a licence allow-list and a fetcher, together: the way
/// tests get checked, licence-cleared clips.
///
/// A licence is checked before a clip is fetched or even read from a warm
/// cache, and a file is used only if its SHA-256 matches the manifest.
pub struct Store<F> {
    manifest: Manifest,
    cache: Cache,
    allowed: LicenseAllowList,
    fetcher: F,
    fills: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl<F: Fetcher> Store<F> {
    /// Makes a store. Nothing is read or fetched until a clip is asked for.
    pub fn new(manifest: Manifest, cache: Cache, allowed: LicenseAllowList, fetcher: F) -> Self {
        Self {
            manifest,
            cache,
            allowed,
            fetcher,
            fills: Mutex::new(HashMap::new()),
        }
    }

    /// Makes sure the clip with id `clip` is in the cache with the right checksum.
    ///
    /// A matching cached file is a [`CacheOutcome::Hit`] and nothing is fetched.
    /// Otherwise the fetcher is called, the bytes are checked and then written
    /// atomically (a partial file is never left at the final path), giving
    /// [`CacheOutcome::Fetched`], or [`CacheOutcome::Refetched`] if a file was
    /// there.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownClip`]; [`Error::LicenseNotAllowed`] (checked first);
    /// [`Error::ChecksumMismatch`] (nothing is cached); any error from the fetcher;
    /// [`Error::Io`].
    ///
    /// Callers on several threads that ask for the same clip take turns: the
    /// first fills the cache and the others then find a hit, so the clip is
    /// fetched once. Different clips do not wait for each other.
    pub fn ensure(&self, clip: &str) -> Result<FetchEntry, Error> {
        let (dataset, clip) = self
            .manifest
            .clip(clip)
            .ok_or_else(|| Error::UnknownClip(clip.into()))?;
        self.allowed.check(&dataset.id, &dataset.license)?;
        let path = self.cache.clip_path(dataset, clip);
        let fill = self.fill_lock(&path);
        let result = {
            let _turn = lock(&fill);
            self.fill(dataset, clip, path.clone())
        };
        self.release_fill_lock(&path, fill);
        result
    }

    fn fill(&self, dataset: &Dataset, clip: &Clip, path: PathBuf) -> Result<FetchEntry, Error> {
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

    fn fill_lock(&self, path: &Path) -> Arc<Mutex<()>> {
        Arc::clone(lock(&self.fills).entry(path.to_path_buf()).or_default())
    }

    fn release_fill_lock(&self, path: &Path, fill: Arc<Mutex<()>>) {
        let mut fills = lock(&self.fills);
        if Arc::strong_count(&fill) == 2 {
            fills.remove(path);
        }
    }

    /// Runs [`Store::ensure`] on every clip of the manifest, in order.
    ///
    /// Every dataset's licence is checked before any clip is touched, so one
    /// disallowed licence fetches nothing. Stops at the first error.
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

    /// Ensures the clip is cached, then decodes it (WAV or FLAC).
    ///
    /// # Errors
    ///
    /// Those of [`Store::ensure`], the decoding errors of [`read_audio`], and
    /// [`Error::InvalidWav`] if the file's sample rate differs from the manifest's.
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
