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
        None
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn clip_path(&self, _dataset: &Dataset, _clip: &Clip) -> PathBuf {
        PathBuf::new()
    }
}
