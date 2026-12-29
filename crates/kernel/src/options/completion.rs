//! A cache reservation can outlive its entry in the directory.
//! Only the owner publishes or retires it. A reader keeps its own
//! cancellation token throughout the wait.
use crate::{CancelToken, RouteError};
use std::sync::{Arc, Condvar, MutexGuard, OnceLock};
use std::time::Duration;

pub(super) struct Completion<T> {
    ready: Condvar,
    result: OnceLock<Option<Arc<T>>>,
}

impl<T> Completion<T> {
    pub(super) fn new() -> Self {
        Self {
            ready: Condvar::new(),
            result: OnceLock::new(),
        }
    }

    /// Use the same directory lock for lookup and removal. Waiting
    /// releases it. No reader holds it while computing a result.
    pub(super) fn wait<S>(
        &self,
        mut directory: MutexGuard<'_, S>,
        cancel: &CancelToken,
    ) -> Result<Option<Arc<T>>, RouteError> {
        loop {
            cancel.check()?;
            if let Some(value) = self.result.get() {
                return Ok(value.clone());
            }
            (directory, _) = self
                .ready
                .wait_timeout(directory, Duration::from_millis(5))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Signal the result after removing the reservation from its
    /// directory. A missing value frees the callers to compute again.
    pub(super) fn finish(&self, result: Option<Arc<T>>) {
        let _ = self.result.set(result);
        self.ready.notify_all();
    }

    #[cfg(test)]
    pub(super) fn is_ready(&self) -> bool {
        self.result.get().is_some()
    }
}
