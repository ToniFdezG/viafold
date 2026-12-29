//! Reserve an active slot before reading a body. Limit both the number
//! of requests waiting for that slot and how long each may wait.

use std::{sync::Arc, time::Duration};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[cfg(test)]
#[path = "../../../../tests/support/http_admission.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Waiting {
    pub(super) capacity: usize,
    pub(super) timeout: Duration,
}

/// One graph's optional admission limits, retained across revision changes.
pub(super) struct Group {
    active: Arc<Semaphore>,
    pending: Semaphore,
}

impl Group {
    pub(super) fn new(workers: usize, max_queued: usize) -> Self {
        Self {
            active: Arc::new(Semaphore::new(workers)),
            pending: Semaphore::new(max_queued),
        }
    }
}

/// Keep both reservations on the blocking worker until its last write.
pub(super) struct Permit {
    _graph: Option<OwnedSemaphorePermit>,
    _worker: OwnedSemaphorePermit,
}

#[derive(Debug)]
pub(super) enum Busy {
    Graph,
    Server,
}

pub(super) struct Admission {
    active: Arc<Semaphore>,
    queue: Option<Queue>,
}

struct Queue {
    pending: Semaphore,
    wait: Duration,
}

impl Admission {
    pub(super) fn new(workers: usize, queue: Option<Waiting>) -> Self {
        Self {
            active: Arc::new(Semaphore::new(workers)),
            queue: queue.map(|limits| Queue {
                pending: Semaphore::new(limits.capacity),
                wait: limits.timeout,
            }),
        }
    }

    pub(super) fn try_enter(&self, graph: Option<&Group>) -> Result<Permit, Busy> {
        let local = graph
            .map(|group| group.active.clone().try_acquire_owned())
            .transpose()
            .map_err(|_| Busy::Graph)?;
        let worker = self
            .active
            .clone()
            .try_acquire_owned()
            .map_err(|_| Busy::Server)?;
        Ok(Permit {
            _graph: local,
            _worker: worker,
        })
    }

    /// Take the graph permit first so a saturated graph cannot tie up
    /// workers needed by other IDs. A queued call counts against both
    /// waiting limits and has one deadline across the two acquisitions.
    pub(super) async fn enter(&self, graph: Option<&Group>) -> Option<Permit> {
        if let Ok(permit) = self.try_enter(graph) {
            return Some(permit);
        }
        let queue = self.queue.as_ref()?;
        let _pending = queue.pending.try_acquire().ok()?;
        let _local = graph
            .map(|group| group.pending.try_acquire())
            .transpose()
            .ok()?;
        super::before_timeout(queue.wait, async {
            let local = match graph {
                Some(group) => Some(group.active.clone().acquire_owned().await.ok()?),
                None => None,
            };
            let worker = self.active.clone().acquire_owned().await.ok()?;
            Some(Permit {
                _graph: local,
                _worker: worker,
            })
        })
        .await?
    }

    #[cfg(test)]
    pub(super) async fn reserve_all(
        &self,
        n: u32,
    ) -> Result<tokio::sync::SemaphorePermit<'_>, tokio::sync::AcquireError> {
        self.active.acquire_many(n).await
    }
}
