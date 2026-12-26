use std::num::NonZeroUsize;

use crate::WenetModel;

/// Settings of a [`WenetStt`](crate::WenetStt).
///
/// Build one from [`Default`] and the `with_*` setters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WenetOptions {
    /// Which weights to load. Default [`WenetModel::Fp32`].
    pub model: WenetModel,
    /// CPU threads that all runs of the stage together compute on. Default 1, which is enough
    /// for live speech. The number is ignored if the system cannot start that many threads.
    pub threads: NonZeroUsize,
}

impl Default for WenetOptions {
    fn default() -> Self {
        Self {
            model: WenetModel::default(),
            threads: NonZeroUsize::MIN,
        }
    }
}

impl WenetOptions {
    /// Sets [`WenetOptions::model`].
    pub fn with_model(mut self, model: WenetModel) -> Self {
        self.model = model;
        self
    }

    /// Sets [`WenetOptions::threads`].
    pub fn with_threads(mut self, threads: NonZeroUsize) -> Self {
        self.threads = threads;
        self
    }
}
