//! Share a cold build only with readers asking for the same service
//! and walking policy. The cache and pending work never own a token.
use super::{CancelToken, Index, Network, RouteError, Service, WalkKey};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const INDEX_BYTES: usize = 16 * 1024 * 1024;
const MAX_PENDING: usize = 8;

#[derive(Clone, Default)]
pub(crate) struct Cache(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    current: Option<Arc<Index>>,
    pending: Vec<Arc<Pending>>,
}

struct Pending {
    service: Arc<Service>,
    walks: Option<WalkKey>,
    ready: Condvar,
    // Waiters may still need the finished value after a different key
    // has replaced it. None means the owner left without a usable result.
    result: OnceLock<Option<Arc<Index>>>,
}

pub(crate) struct Reader<'a> {
    cache: &'a Cache,
    pub(super) cancel: &'a CancelToken,
}

pub(super) struct Lookup<'a> {
    pub prior: Option<Arc<Index>>,
    pub action: Action<'a>,
}

pub(super) enum Action<'a> {
    Reuse,
    Prepare(Reservation<'a>),
    Private,
}

pub(super) struct Reservation<'a> {
    cache: &'a Cache,
    job: Arc<Pending>,
}

impl Cache {
    pub(crate) fn reader<'a>(&'a self, cancel: &'a CancelToken) -> Reader<'a> {
        Reader {
            cache: self,
            cancel,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<'a> Reader<'a> {
    pub(super) fn lookup(
        self,
        allowed: &[bool],
        active: &[bool],
        equal_stops: bool,
        walks: Option<WalkKey>,
    ) -> Result<Lookup<'a>, RouteError> {
        let matches = |s: &Service| s.matches(allowed, active, equal_stops);
        let mut copied = None;
        loop {
            self.cancel.check()?;
            let mut state = self.cache.lock();
            let prior = state
                .current
                .as_ref()
                .filter(|i| matches(&i.service))
                .cloned();
            if prior
                .as_ref()
                .is_some_and(|i| walks.is_none() || i.walks == walks)
            {
                return Ok(Lookup {
                    prior,
                    action: Action::Reuse,
                });
            }
            if let Some(job) = state
                .pending
                .iter()
                .find(|j| j.walks == walks && matches(&j.service))
                .cloned()
            {
                drop(prior);
                // A failed owner does not cancel its peers. Retry the lookup
                // so that one of them can take over.
                if let Some(index) = job.wait(state, self.cancel)? {
                    return Ok(Lookup {
                        prior: Some(index),
                        action: Action::Reuse,
                    });
                }
                continue;
            }

            // Bound bookkeeping separately from the one resident index.
            // Further keys can still run without replacing a cached value.
            let used: usize = state.pending.iter().map(|j| j.service.bytes()).sum();
            if state.pending.len() >= MAX_PENDING
                || allowed.len() + active.len() > INDEX_BYTES - used
            {
                return Ok(Lookup {
                    prior,
                    action: Action::Private,
                });
            }
            let Some(service) = prior
                .as_ref()
                .map(|i| i.service.clone())
                .or_else(|| copied.take())
            else {
                // Copy a new mask outside the lock and recheck before claiming it.
                drop(state);
                copied = Some(Arc::new(Service {
                    allowed: allowed.into(),
                    active: active.into(),
                    equal_stops,
                }));
                continue;
            };
            let job = Arc::new(Pending {
                service,
                walks,
                ready: Condvar::new(),
                result: OnceLock::new(),
            });
            state.pending.push(job.clone());
            let owner = Reservation {
                cache: self.cache,
                job,
            };
            return Ok(Lookup {
                prior,
                action: Action::Prepare(owner),
            });
        }
    }
}

impl Pending {
    fn wait(
        &self,
        mut state: MutexGuard<'_, State>,
        cancel: &CancelToken,
    ) -> Result<Option<Arc<Index>>, RouteError> {
        loop {
            cancel.check()?;
            if let Some(index) = self.result.get() {
                return Ok(index.clone());
            }
            (state, _) = self
                .ready
                .wait_timeout(state, Duration::from_millis(5))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

impl Reservation<'_> {
    pub(super) fn publish(self, net: &Network) {
        let index = Arc::new(Index {
            service: self.job.service.clone(),
            walks: self.job.walks,
            runs: net.runs.clone(),
            links: net.links.clone(),
            graph: net.graph.clone(),
        });
        if index.payload() <= INDEX_BYTES {
            let mut state = self.cache.lock();
            // A rates-only result cannot displace a completed journey
            // index for the same service.
            let keep = index.walks.is_none()
                && state
                    .current
                    .as_ref()
                    .is_some_and(|i| i.service == index.service);
            if !keep {
                let prior = state.current.replace(index.clone());
                drop(state);
                drop(prior);
            }
        }
        // Larger values can serve the waiting readers without becoming
        // resident. Only this reservation can set the result.
        let _ = self.job.result.set(Some(index));
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut state = self.cache.lock();
        state.pending.retain(|p| !Arc::ptr_eq(p, &self.job));
        self.job.result.get_or_init(|| None);
        drop(state);
        self.job.ready.notify_all();
    }
}

#[cfg(test)]
mod tests;
