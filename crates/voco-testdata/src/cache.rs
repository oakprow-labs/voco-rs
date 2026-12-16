use std::path::{Path, PathBuf};

use crate::{Clip, Dataset};

/// The directory where downloaded clips are kept between runs.
///
/// A clip lives at `<root>/<dataset id>[/<revision>]/<clip path>`; see
/// [`Cache::clip_path`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    /// Makes a cache rooted at `root`. Nothing is created until a clip is stored.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The per-user cache, in a `voco/testdata` directory under the platform's
    /// cache base.
    ///
    /// The base is `XDG_CACHE_HOME` if set, else `LOCALAPPDATA` on Windows,
    /// `$HOME/Library/Caches` on macOS, or `$HOME/.cache` elsewhere. A variable
    /// that is unset or holds a relative path is ignored; if no usable base is
    /// found the result is `None`.
    pub fn user_default() -> Option<Self> {
        let env_path = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let base = if let Some(xdg) = env_path("XDG_CACHE_HOME") {
            xdg
        } else if cfg!(windows) {
            env_path("LOCALAPPDATA")?
        } else if cfg!(target_os = "macos") {
            env_path("HOME")?.join("Library/Caches")
        } else {
            env_path("HOME")?.join(".cache")
        };
        Some(Self::new(base.join("voco").join("testdata")))
    }

    /// The directory this cache was made with.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where `clip` of `dataset` is stored.
    ///
    /// The path is `<root>/<dataset id>/<revision>/<clip path>`, or
    /// `<root>/<dataset id>/<clip path>` when the dataset has no revision, so a new
    /// pinned revision never reuses an older revision's files.
    pub fn clip_path(&self, dataset: &Dataset, clip: &Clip) -> PathBuf {
        let dataset_dir = self.root.join(&dataset.id);
        if dataset.revision.is_empty() {
            dataset_dir.join(&clip.path)
        } else {
            dataset_dir.join(&dataset.revision).join(&clip.path)
        }
    }
}
