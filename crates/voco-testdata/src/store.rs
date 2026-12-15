use std::fmt;
use std::path::PathBuf;

use crate::{Audio, Cache, Clip, Dataset, Error, LicenseAllowList, Manifest, Segment};

pub trait Fetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoFetcher;

impl Fetcher for NoFetcher {
    fn fetch(&self, _dataset: &Dataset, _clip: &Clip) -> Result<Vec<u8>, Error> {
        Err(Error::NotImplemented)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CacheOutcome {
    Hit,
    Fetched,
    Refetched,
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
    fn fmt(&self, _f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

    pub fn ensure(&self, _clip: &str) -> Result<FetchEntry, Error> {
        let _ = (&self.manifest, &self.cache, &self.allowed, &self.fetcher);
        Err(Error::NotImplemented)
    }

    pub fn ensure_all(&self) -> Result<FetchReport, Error> {
        Err(Error::NotImplemented)
    }

    pub fn load(&self, _clip: &str) -> Result<LoadedClip, Error> {
        Err(Error::NotImplemented)
    }
}
