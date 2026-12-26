//! Audio test data for voco: a manifest of licence-checked clips with ground-truth
//! segments, a hash-checked download cache, WAV and FLAC readers, and a seeded
//! synthetic clip generator.
//!
//! The [`Store`] ties them together. The HTTPS fetcher, `HttpFetcher`, is
//! behind the `fetch` feature.

mod audio;
mod cache;
mod error;
mod flac;
mod hash;
#[cfg(feature = "fetch")]
mod hidden;
#[cfg(feature = "fetch")]
mod http;
mod license;
mod manifest;
mod store;
mod synth;
#[cfg(feature = "fetch")]
mod tar_gz;

pub use audio::{Audio, read_wav, write_wav};
pub use cache::Cache;
pub use error::Error;
pub use flac::{read_audio, read_flac};
pub use hash::sha256_hex;
#[cfg(feature = "fetch")]
pub use http::HttpFetcher;
pub use license::LicenseAllowList;
pub use manifest::{ArchiveMember, Clip, Dataset, Manifest, Segment, SegmentLabel};
pub use store::{CacheOutcome, FetchEntry, FetchReport, Fetcher, LoadedClip, NoFetcher, Store};
pub use synth::{Synth, SynthSpec, synthesize};
