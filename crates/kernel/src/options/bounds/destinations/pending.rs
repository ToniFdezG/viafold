//! Coordinate a miss only when a stored entry could fit. Keys for
//! unrelated destinations never wait for one another's search.
use super::{
    Bounds, Destinations, Entry, Key, Limits, Row, StopLeg, StopRows, Storage, Store, TimeBounds,
    MAX_ENTRY,
};
use crate::options::completion::Completion;
use crate::{CancelToken, RouteError};
use std::mem::{size_of, size_of_val};
use std::sync::{Arc, MutexGuard};

const MAX_PENDING: usize = 8;

pub(super) struct Pending {
    key: Key,
    done: Completion<Entry>,
}

enum Lookup<'a> {
    Hit(Arc<Entry>),
    Build(Reservation<'a>),
    Private,
}

struct Reservation<'a> {
    cache: &'a Destinations,
    job: Arc<Pending>,
    result: Option<Entry>,
}

impl Destinations {
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lookup(
        &self,
        limits: Limits,
        egress: &[StopLeg],
        stops: usize,
        cancel: &CancelToken,
    ) -> Result<Lookup<'_>, RouteError> {
        let mut proposed = None;
        loop {
            cancel.check()?;
            let mut store = self.lock();
            if let Some(entry) = store.find(limits, egress) {
                return Ok(Lookup::Hit(entry));
            }
            if let Some(job) = store
                .pending
                .iter()
                .find(|job| job.key.matches(limits, egress))
                .cloned()
            {
                // Values outside the packed range are known only after
                // the search. Do not serialize all readers on a retry.
                return Ok(match job.done.wait(store, cancel)? {
                    Some(entry) => Lookup::Hit(entry),
                    None => Lookup::Private,
                });
            }
            let stride = if limits.walk {
                size_of::<[Row; 2]>()
            } else {
                size_of::<TimeBounds>()
            };
            let budget = MAX_ENTRY.checked_sub(size_of_val(egress));
            if store.pending.len() >= MAX_PENDING
                || budget.is_none_or(|bytes| stops > bytes / stride)
            {
                return Ok(Lookup::Private);
            }
            if let Some(job) = proposed.take() {
                store.pending.push(Arc::clone(&job));
                return Ok(Lookup::Build(Reservation {
                    cache: self,
                    job,
                    result: None,
                }));
            }
            // Copy at most one key per caller outside the lock. Recheck
            // both lists and the count before claiming the reservation.
            drop(store);
            proposed = Some(Arc::new(Pending {
                key: Key::new(limits, egress),
                done: Completion::new(),
            }));
        }
    }

    pub(super) fn get_or_compute(
        &self,
        limits: Limits,
        egress: &[StopLeg],
        stops: usize,
        cancel: &CancelToken,
        compute: impl FnOnce() -> Bounds,
    ) -> Result<Bounds, RouteError> {
        let lookup = self.lookup(limits, egress, stops, cancel)?;
        if let Lookup::Hit(entry) = lookup {
            return Ok(entry.into_bounds());
        }
        let bounds = compute();
        if let (Lookup::Build(owner), Storage::Computed(rows)) = (lookup, &bounds.0) {
            owner.publish(rows);
        }
        cancel.check()?;
        Ok(bounds)
    }
}

impl Reservation<'_> {
    fn publish(mut self, rows: &StopRows) {
        self.result = Entry::encode(&self.job.key, rows);
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut store = self.cache.lock();
        store.pending.retain(|p| !Arc::ptr_eq(p, &self.job));
        let result = self.result.take().map(|entry| store.keep(entry));
        drop(store);
        self.job.done.finish(result);
    }
}

#[cfg(test)]
mod tests;
