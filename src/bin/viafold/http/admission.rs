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

    pub(super) fn try_enter(&self) -> Option<OwnedSemaphorePermit> {
        self.active.clone().try_acquire_owned().ok()
    }

    /// Keep the uncontended path timer-free. When busy, hold a waiting
    /// permit only until admission, timeout or request cancellation.
    pub(super) async fn enter(&self) -> Option<OwnedSemaphorePermit> {
        if let Some(permit) = self.try_enter() {
            return Some(permit);
        }
        let queue = self.queue.as_ref()?;
        let _pending = queue.pending.try_acquire().ok()?;
        super::before_timeout(queue.wait, self.active.clone().acquire_owned())
            .await?
            .ok()
    }

    #[cfg(test)]
    pub(super) async fn reserve_all(
        &self,
        n: u32,
    ) -> Result<tokio::sync::SemaphorePermit<'_>, tokio::sync::AcquireError> {
        self.active.acquire_many(n).await
    }
}
