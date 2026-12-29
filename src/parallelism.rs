//! Share auxiliary threads across parallel queries without queuing work.
//! Only the reservation counters are protected by a lock.

use crate::Engine;
use std::sync::{Arc, Mutex};

#[cfg(test)]
#[path = "../tests/support/parallelism.rs"]
mod tests;

impl Engine {
    /// Share a routing thread budget between this engine and subsequent
    /// snapshots created with [Self::with_realtime].
    ///
    /// The application admits at most `callers` simultaneous calls.
    /// `total` includes those calling threads. For example, four callers
    /// and ten total threads allow six extra workers between them.
    /// Set equal counts to keep work on the callers alone. By default
    /// each call has only its own [crate::Limits::threads] restriction.
    ///
    /// The caller count must be positive and the total at least that
    /// large. This method does not limit admission. Exceeding `callers`
    /// adds calling threads but cannot increase the number of extras.
    /// Graph construction and raw calls through [Self::network] are outside
    /// this budget. Request validation still uses the original limits.
    pub fn with_routing_threads(self, callers: usize, total: usize) -> Result<Self, String> {
        Ok(self.with_routing_budget(&RoutingBudget::new(callers, total)?))
    }

    /// Join the same budget as other engines and their realtime snapshots.
    /// This replaces any previous assignment on this engine. Existing views
    /// retain their own assignment. Limit callers across the entire group.
    #[must_use]
    pub fn with_routing_budget(mut self, budget: &RoutingBudget) -> Self {
        self.parallelism = budget.0.clone();
        self
    }
}

/// A shared allowance for auxiliary routing threads across networks.
///
/// Cloning a budget shares its remaining capacity. Constructing another
/// budget creates an independent allowance. The caller must bound admission
/// separately, including calls on older revisions. Queries never queue here.
/// A smaller grant changes the worker count, not the requested search limits.
///
/// ```
/// use viafold::{Engine, RoutingBudget};
///
/// fn share(first: Engine, second: Engine) -> Result<[Engine; 2], String> {
///     let budget = RoutingBudget::new(4, 6)?;
///     Ok([first, second].map(|graph| graph.with_routing_budget(&budget)))
/// }
/// ```
#[derive(Clone)]
pub struct RoutingBudget(Parallelism);

impl RoutingBudget {
    /// Reserve room for `callers` simultaneous application threads within
    /// `total` routing threads. Returns an error for zero callers or a total
    /// below that count. Equal counts disable auxiliary threads. This value
    /// holds counters only. It never creates or owns worker threads.
    pub fn new(callers: usize, total: usize) -> Result<Self, String> {
        if callers == 0 || total < callers {
            return Err(
                "routing threads must cover at least one caller and all admitted calls".into(),
            );
        }
        let pool = if callers == total {
            Parallelism::CallerOnly
        } else {
            Parallelism::Shared(Arc::new(Mutex::new(Capacity {
                callers,
                active: 0,
                free: total - callers,
            })))
        };
        Ok(Self(pool))
    }
}

#[derive(Clone, Default)]
pub(crate) enum Parallelism {
    #[default]
    Independent,
    CallerOnly,
    Shared(Arc<Mutex<Capacity>>),
}

pub(crate) struct Capacity {
    callers: usize,
    active: usize,
    free: usize,
}

impl Capacity {
    /// Leave a share for the remaining callers. If a small job requests
    /// fewer workers, later jobs can use the surplus immediately.
    fn take(&mut self, wanted: usize) -> usize {
        let remaining = self.callers.saturating_sub(self.active).max(1);
        let granted = wanted.min(self.free.div_ceil(remaining));
        if granted > 0 {
            self.free -= granted;
            self.active += 1;
        }
        granted
    }
}

/// Keep the reservation alive for the lifetime of the prepared query.
pub(crate) struct Workers<'a> {
    pool: Option<&'a Mutex<Capacity>>,
    count: usize,
}

impl Parallelism {
    pub(crate) fn reserve(&self, requested: usize) -> Workers<'_> {
        debug_assert!(requested > 0, "validate limits before reserving threads");
        let mut workers = Workers {
            pool: None,
            count: 1,
        };
        match self {
            Self::Independent => workers.count = requested,
            Self::Shared(pool) if requested > 1 => {
                let extra = pool
                    .lock()
                    .expect("thread budget poisoned")
                    .take(requested - 1);
                if extra > 0 {
                    workers.pool = Some(pool);
                    workers.count += extra;
                }
            }
            _ => {}
        }
        workers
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
            let mut capacity = pool.lock().expect("thread budget poisoned");
            capacity.free += self.count - 1;
            capacity.active -= 1;
        }
    }
}
