use std::time::Duration;

use crate::{Error, LicenseAllowList};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SegmentLabel {
    Speech,
    Noise,
    Music,
    Overlap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Segment {
    pub label: SegmentLabel,
    pub start: Duration,
    pub end: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Clip {
    pub id: String,
    pub path: String,
    pub sha256: String,
    pub sample_rate: u32,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Dataset {
    pub id: String,
    pub name: String,
    pub license: String,
    pub license_url: String,
    pub source_url: String,
    pub repo: String,
    pub revision: String,
    pub attribution: String,
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    datasets: Vec<Dataset>,
}

impl Manifest {
    pub fn parse(_text: &str) -> Result<Self, Error> {
        Err(Error::NotImplemented)
    }

    pub fn bundled() -> Result<Self, Error> {
        Self::parse(include_str!("../data/manifest.toml"))
    }

    pub fn datasets(&self) -> &[Dataset] {
        &self.datasets
    }

    pub fn clip(&self, _id: &str) -> Option<(&Dataset, &Clip)> {
        None
    }

    pub fn check_licenses(&self, _allowed: &LicenseAllowList) -> Result<(), Error> {
        Err(Error::NotImplemented)
    }
}
