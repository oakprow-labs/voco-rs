use std::collections::HashSet;
use std::time::Duration;

use serde::Deserialize;

use crate::{Error, LicenseAllowList};

const SCHEMA: u32 = 1;
const MAX_MEMBER_NAME: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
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
pub struct ArchiveMember {
    pub path: String,
    pub prefix_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Clip {
    pub id: String,
    pub path: String,
    pub url: Option<String>,
    pub archive: Option<ArchiveMember>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    schema: u32,
    #[serde(default)]
    dataset: Vec<RawDataset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDataset {
    id: String,
    name: String,
    license: String,
    license_url: String,
    source_url: String,
    repo: Option<String>,
    revision: Option<String>,
    attribution: String,
    #[serde(default)]
    clip: Vec<RawClip>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawClip {
    id: String,
    path: String,
    url: Option<String>,
    member: Option<String>,
    prefix_bytes: Option<u64>,
    sha256: String,
    sample_rate: u32,
    #[serde(default)]
    segment: Vec<RawSegment>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSegment {
    label: SegmentLabel,
    start_ms: u64,
    end_ms: u64,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let raw: RawManifest = toml::from_str(text).map_err(|err| invalid(err.to_string()))?;
        if raw.schema != SCHEMA {
            return Err(invalid(format!("unsupported schema {}", raw.schema)));
        }
        let mut dataset_ids = HashSet::new();
        let mut clip_ids = HashSet::new();
        let mut datasets = Vec::with_capacity(raw.dataset.len());
        for raw_dataset in raw.dataset {
            if !dataset_ids.insert(raw_dataset.id.clone()) {
                return Err(invalid(format!("duplicate dataset id {}", raw_dataset.id)));
            }
            datasets.push(build_dataset(raw_dataset, &mut clip_ids)?);
        }
        Ok(Self { datasets })
    }

    pub fn bundled() -> Result<Self, Error> {
        Self::parse(include_str!("../data/manifest.toml"))
    }

    pub fn datasets(&self) -> &[Dataset] {
        &self.datasets
    }

    pub fn clip(&self, id: &str) -> Option<(&Dataset, &Clip)> {
        self.datasets.iter().find_map(|dataset| {
            dataset
                .clips
                .iter()
                .find(|clip| clip.id == id)
                .map(|clip| (dataset, clip))
        })
    }

    pub fn check_licenses(&self, allowed: &LicenseAllowList) -> Result<(), Error> {
        self.datasets
            .iter()
            .try_for_each(|dataset| allowed.check(&dataset.id, &dataset.license))
    }
}

fn build_dataset(raw: RawDataset, clip_ids: &mut HashSet<String>) -> Result<Dataset, Error> {
    if !is_safe_component(&raw.id) {
        return Err(invalid(format!(
            "dataset id {:?} is not a plain name",
            raw.id
        )));
    }
    for (field, value) in [
        ("name", &raw.name),
        ("license", &raw.license),
        ("license_url", &raw.license_url),
        ("source_url", &raw.source_url),
        ("attribution", &raw.attribution),
    ] {
        if value.trim().is_empty() {
            return Err(invalid(format!("dataset {}: {field} is blank", raw.id)));
        }
    }
    let (repo, revision) = match (raw.repo, raw.revision) {
        (Some(repo), Some(revision)) => {
            if repo.trim().is_empty() {
                return Err(invalid(format!("dataset {}: repo is blank", raw.id)));
            }
            if !is_lower_hex(&revision, 40) {
                return Err(invalid(format!(
                    "dataset {}: revision must be 40 lowercase hex digits",
                    raw.id
                )));
            }
            (repo, revision)
        }
        (None, None) => {
            if let Some(clip) = raw.clip.iter().find(|clip| clip.url.is_none()) {
                return Err(invalid(format!(
                    "dataset {}: clip {} has no url and the dataset has no repo",
                    raw.id, clip.id
                )));
            }
            (String::new(), String::new())
        }
        _ => {
            return Err(invalid(format!(
                "dataset {}: repo and revision must be given together",
                raw.id
            )));
        }
    };
    let mut clips = Vec::with_capacity(raw.clip.len());
    for raw_clip in raw.clip {
        if !clip_ids.insert(raw_clip.id.clone()) {
            return Err(invalid(format!("duplicate clip id {}", raw_clip.id)));
        }
        clips.push(build_clip(raw_clip)?);
    }
    Ok(Dataset {
        id: raw.id,
        name: raw.name,
        license: raw.license,
        license_url: raw.license_url,
        source_url: raw.source_url,
        repo,
        revision,
        attribution: raw.attribution,
        clips,
    })
}

fn build_clip(raw: RawClip) -> Result<Clip, Error> {
    if raw.id.trim().is_empty() {
        return Err(invalid("clip id is blank".into()));
    }
    if !is_safe_path(&raw.path) {
        return Err(Error::InvalidPath(raw.path));
    }
    if let Some(url) = &raw.url
        && !is_absolute_url(url)
    {
        return Err(invalid(format!(
            "clip {}: url {url:?} is not an absolute URL",
            raw.id
        )));
    }
    let archive = build_archive(&raw)?;
    if !is_lower_hex(&raw.sha256, 64) {
        return Err(invalid(format!(
            "clip {}: sha256 must be 64 lowercase hex digits",
            raw.id
        )));
    }
    if raw.sample_rate == 0 {
        return Err(invalid(format!("clip {}: sample_rate is zero", raw.id)));
    }
    let mut segments = Vec::with_capacity(raw.segment.len());
    for segment in raw.segment {
        if segment.start_ms >= segment.end_ms {
            return Err(invalid(format!(
                "clip {}: segment start_ms must be before end_ms",
                raw.id
            )));
        }
        segments.push(Segment {
            label: segment.label,
            start: Duration::from_millis(segment.start_ms),
            end: Duration::from_millis(segment.end_ms),
        });
    }
    Ok(Clip {
        id: raw.id,
        path: raw.path,
        url: raw.url,
        archive,
        sha256: raw.sha256,
        sample_rate: raw.sample_rate,
        segments,
    })
}

fn build_archive(raw: &RawClip) -> Result<Option<ArchiveMember>, Error> {
    let (path, prefix_bytes) = match (&raw.member, raw.prefix_bytes) {
        (None, None) => return Ok(None),
        (Some(path), Some(prefix_bytes)) => (path, prefix_bytes),
        _ => {
            return Err(invalid(format!(
                "clip {}: member and prefix_bytes must be given together",
                raw.id
            )));
        }
    };
    if raw.url.is_none() {
        return Err(invalid(format!(
            "clip {}: an archive member needs the archive's url",
            raw.id
        )));
    }
    if path.trim().is_empty() || path.len() > MAX_MEMBER_NAME || path.contains('\0') {
        return Err(invalid(format!(
            "clip {}: member must be a tar name of 1 to {MAX_MEMBER_NAME} bytes",
            raw.id
        )));
    }
    if prefix_bytes == 0 {
        return Err(invalid(format!("clip {}: prefix_bytes is zero", raw.id)));
    }
    Ok(Some(ArchiveMember {
        path: path.clone(),
        prefix_bytes,
    }))
}

fn is_absolute_url(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, rest)| {
        !scheme.is_empty()
            && scheme.chars().all(|c| c.is_ascii_alphanumeric())
            && !rest.is_empty()
            && !rest.starts_with('/')
            && !url.chars().any(char::is_whitespace)
    })
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_safe_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn is_safe_path(path: &str) -> bool {
    path.split('/').all(is_safe_component_lenient)
}

fn is_safe_component_lenient(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':', '\0'])
}

fn invalid(reason: String) -> Error {
    Error::InvalidManifest { reason }
}
