//! Share auxiliary routing threads across simultaneous calls. The
//! application controls admission. A query always has its caller.

use crate::Engine;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(test)]
#[path = "../tests/support/parallelism.rs"]
mod tests;

impl Engine {
    /// Limit additional routing threads shared by this engine and the
    /// snapshots derived from it with [Self::with_realtime].
    ///
    /// Each active call can still use its calling thread. For a service
    /// admitting four calls at once, `with_max_extra_threads(2)` allows
    /// at most six routing threads across them. Zero runs all routing
    /// on the calling threads. The default has no cross-call limit.
    /// This does not control raw kernel calls through [Self::network].
    ///
    /// Parallel stages borrow available threads without blocking and
    /// return them on exit. The request's original thread count still
    /// determines validation and memory checks.
    #[must_use]
    pub fn with_max_extra_threads(mut self, count: usize) -> Self {
        self.parallelism = Parallelism(Some(Arc::new(AtomicUsize::new(count))));
        self
    }
}

#[derive(Clone, Default)]
pub(crate) struct Parallelism(Option<Arc<AtomicUsize>>);

/// Keep the reservation alive for the lifetime of the prepared query.
pub(crate) struct Workers<'a> {
    pool: Option<&'a AtomicUsize>,
    count: usize,
}

impl Parallelism {
    pub(crate) fn reserve(&self, requested: usize) -> Workers<'_> {
        debug_assert!(requested > 0, "validate limits before reserving threads");
        let Some(pool) = self.0.as_deref().filter(|_| requested > 1) else {
            return Workers {
                pool: None,
                count: requested,
            };
        };
        // This is a count, never a publication barrier for search data.
        let wanted = requested - 1;
        let granted = pool
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                (left > 0).then(|| left.saturating_sub(wanted))
            })
            .map_or(0, |left| left.min(wanted));
        Workers {
            pool: (granted > 0).then_some(pool),
            count: granted + 1,
        }
    }
}

impl Workers<'_> {
    pub(crate) fn count(&self) -> usize {
        self.count
    }
}

impl Drop for Workers<'_> {
    fn drop(&mut self) {
        if let Some(pool) = self.pool {
            pool.fetch_add(self.count - 1, Ordering::Relaxed);
        }
    }
}
