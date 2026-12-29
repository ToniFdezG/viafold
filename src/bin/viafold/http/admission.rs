//! One active permit per request body and producer. Optionally keep at most
//! one waiting request per worker, without reading its body.

use std::{sync::Arc, time::Duration};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[cfg(test)]
#[path = "../../../../tests/support/http_admission.rs"]
mod tests;

pub(super) struct Admission {
    active: Arc<Semaphore>,
    queue: Option<Queue>,
}

struct Queue {
    pending: Semaphore,
    wait: Duration,
}

impl Admission {
    pub(super) fn new(workers: usize, wait: Option<Duration>) -> Self {
        Self {
            active: Arc::new(Semaphore::new(workers)),
            queue: wait.map(|wait| Queue {
                pending: Semaphore::new(workers),
                wait,
            }),
        }
    }

    /// Keep the uncontended path timer-free. When busy, hold a waiting
    /// permit only until admission, timeout or request cancellation.
    pub(super) async fn enter(&self) -> Option<OwnedSemaphorePermit> {
        if let Ok(permit) = self.active.clone().try_acquire_owned() {
            return Some(permit);
        }
        let queue = self.queue.as_ref()?;
        let _pending = queue.pending.try_acquire().ok()?;
        tokio::time::timeout(queue.wait, self.active.clone().acquire_owned())
            .await
            .ok()?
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
