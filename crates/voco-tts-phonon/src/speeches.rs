use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use voco_core::Error;

use crate::run::{Shared, TOKEN_CHECK};

/// Speeches of runs that are over that may still be stopping when a new one starts.
const OLD_SPEECHES: usize = 2;

/// The speeches a model is computing, over all runs.
///
/// A model stops only between two steps, so the speech of a cancelled run goes on for a while.
/// A new speech does not wait for that, unless more than [`OLD_SPEECHES`] such speeches are
/// left: then someone interrupts faster than the model can stop, and each speech added would
/// slow down all the others.
#[derive(Default)]
pub(crate) struct Speeches {
    computing: Mutex<Vec<Arc<Shared>>>,
    ended: Condvar,
}

impl Speeches {
    /// Blocks until `run` may start a speech, which counts until the returned guard is dropped.
    pub(crate) fn admit<'a>(&'a self, run: &'a Arc<Shared>) -> Result<Computing<'a>, Error> {
        let mut computing = self.computing();
        loop {
            if run.is_over() {
                return Err(Error::Cancelled);
            }
            if computing.iter().filter(|run| run.is_over()).count() <= OLD_SPEECHES {
                computing.push(Arc::clone(run));
                return Ok(Computing {
                    speeches: self,
                    run,
                });
            }
            let woken = self.ended.wait_timeout(computing, TOKEN_CHECK);
            computing = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn computing(&self) -> MutexGuard<'_, Vec<Arc<Shared>>> {
        self.computing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Computing<'a> {
    speeches: &'a Speeches,
    run: &'a Arc<Shared>,
}

impl Drop for Computing<'_> {
    fn drop(&mut self) {
        let mut computing = self.speeches.computing();
        if let Some(at) = computing.iter().position(|run| Arc::ptr_eq(run, self.run)) {
            computing.swap_remove(at);
        }
        self.speeches.ended.notify_all();
    }
}
