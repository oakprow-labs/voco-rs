use std::path::{Path, PathBuf};

use crate::{Clip, Dataset};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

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

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn clip_path(&self, dataset: &Dataset, clip: &Clip) -> PathBuf {
        let dataset_dir = self.root.join(&dataset.id);
        if dataset.revision.is_empty() {
            dataset_dir.join(&clip.path)
        } else {
            dataset_dir.join(&dataset.revision).join(&clip.path)
        }
    }
}
