//! Group active trips by arrival order. A group needs at most one
//! boarded vehicle. Groups compete at every stop, so a later departure
//! can win downstream without erasing earlier calls.

#[cfg(test)]
mod tests;

use crate::transit::events::TripClocks;
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// Like the journey service index, retain one service mask and at most
// 16 MiB of payload. A search can finish with an evicted plan.
const INDEX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(super) enum Order {
    Natural(usize),
    // Arrivals stay ordered, departures stay ordered at stride two.
    Interleaved(usize),
    Split(Arc<Plan>),
    Scan(usize),
}

#[derive(Debug)]
pub(super) struct Plan {
    pub(super) ranks: Box<[u32]>,
    pub(super) cuts: Box<[u32]>,
}

// A completed plan needs no lock. The cold path must allow a cancelled
// builder to leave the slot vacant for the next reader.
#[derive(Debug, Default)]
struct Entry {
    // None records that this plan did not fit. Later readers build their
    // own copy without queuing behind a lock for an uncacheable plan.
    ready: OnceLock<Option<Order>>,
    building: Mutex<()>,
}

#[derive(Default, Debug)]
pub(in crate::transit) struct OrderCache(Mutex<Option<Arc<Calendar>>>);

// Layers are cloned before applying scenarios, predictions and neighbouring
// service days. Never carry a grouping across that boundary.
impl Clone for OrderCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Debug, Default)]
pub(super) struct Calendar {
    active: Box<[bool]>,
    patterns: usize,
    entries: OnceLock<Box<[Entry]>>,
    remaining: AtomicUsize,
}

impl OrderCache {
    pub(super) fn calendar(&self, active: &[bool], patterns: usize) -> Arc<Calendar> {
        let directory = patterns.saturating_mul(size_of::<Entry>());
        let Some(remaining) =
            INDEX_BYTES.checked_sub(directory.saturating_add(size_of_val(active)))
        else {
            // No directory. Compute each order for this request only.
            return Arc::default();
        };
        let mut current = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(c) = current.as_ref() {
            if c.patterns == patterns && &*c.active == active {
                return Arc::clone(c);
            }
        }
        let next = Arc::new(Calendar {
            active: active.into(),
            patterns,
            entries: OnceLock::new(),
            remaining: AtomicUsize::new(remaining),
        });
        let previous = current.replace(Arc::clone(&next));
        drop(current);
        drop(previous);
        next
    }
}

impl Calendar {
    pub(super) fn ready(&self, pi: usize) -> Option<&Order> {
        self.entries.get()?.get(pi)?.ready.get()?.as_ref()
    }

    /// A route filter selects a whole pattern, never a subset of its trips.
    /// Active clocks are in original order with validated stop counts.
    pub(super) fn order(
        &self,
        pattern: usize,
        stops: usize,
        trips: &mut [TripClocks<'_>],
        cancel: &CancelToken,
    ) -> Result<Order, RouteError> {
        let entries = self
            .entries
            .get_or_init(|| (0..self.patterns).map(|_| Entry::default()).collect());
        let order = match entries.get(pattern) {
            Some(entry) => self.cached(entry, stops, trips, cancel)?,
            None => Order::build(stops, trips, cancel)?,
        };
        if let Order::Split(plan) = &order {
            let mut ordered = Vec::with_capacity(trips.len());
            for ranks in plan.ranks.chunks(RECORDS_PER_CHECK) {
                cancel.check()?;
                ordered.extend(ranks.iter().map(|&r| trips[r as usize]));
            }
            trips.copy_from_slice(&ordered);
        }
        Ok(order)
    }

    fn cached(
        &self,
        entry: &Entry,
        stops: usize,
        trips: &[TripClocks<'_>],
        cancel: &CancelToken,
    ) -> Result<Order, RouteError> {
        let reuse = |cached: &Option<Order>| {
            cached
                .clone()
                .map_or_else(|| Order::build(stops, trips, cancel), Ok)
        };
        // Only readers of this pattern wait. Cancellation leaves the slot empty.
        if let Some(cached) = entry.ready.get() {
            return reuse(cached);
        }
        let guard = entry
            .building
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cached) = entry.ready.get() {
            drop(guard);
            return reuse(cached);
        }
        let order = Order::build(stops, trips, cancel)?;
        if let Order::Split(plan) = &order {
            let bytes = size_of::<Plan>() + size_of_val(&*plan.ranks) + size_of_val(&*plan.cuts);
            // Cache pressure must not change group order or path ties.
            if self
                .remaining
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    n.checked_sub(bytes)
                })
                .is_err()
            {
                let _ = entry.ready.set(None);
                return Ok(order);
            }
        }
        let _ = entry.ready.set(Some(order.clone()));
        Ok(order)
    }
}

impl Order {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Natural(n) | Self::Interleaved(n) | Self::Scan(n) => *n,
            Self::Split(plan) => plan.ranks.len(),
        }
    }

    fn build(
        stops: usize,
        trips: &[TripClocks<'_>],
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        for (i, pair) in trips.windows(2).enumerate() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            if !precedes(pair[0], pair[1], stops) {
                if interleaved(stops, trips, cancel)? {
                    return Ok(Self::Interleaved(trips.len()));
                }
                return Self::partition(stops, trips, cancel);
            }
        }
        Ok(Self::Natural(trips.len()))
    }

    /// Append to the first group whose last run does not pass this one.
    /// Transitivity makes checking the tail sufficient. Stop before a dense
    /// antichain can require quadratic work. One run per scan is always safe.
    fn partition(
        stops: usize,
        trips: &[TripClocks<'_>],
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        if trips.len() > (INDEX_BYTES - size_of::<Plan>()) / (2 * size_of::<u32>()) {
            return Ok(Self::Scan(trips.len()));
        }
        let mut chains = Vec::<Vec<u32>>::new();
        let limit = trips.len() * (trips.len().ilog2() as usize + 1);
        let mut comparisons = 0;
        'trip: for (i, &current) in trips.iter().enumerate() {
            for chain in &mut chains {
                cancel.check_every(comparisons, RECORDS_PER_CHECK)?;
                if comparisons == limit {
                    return Ok(Self::Scan(trips.len()));
                }
                comparisons += 1;
                let earlier = trips[*chain.last().unwrap() as usize];
                if precedes(earlier, current, stops) {
                    chain.push(i as u32);
                    continue 'trip;
                }
            }
            chains.push(vec![i as u32]);
        }
        let mut ranks = Vec::with_capacity(trips.len());
        let mut cuts = Vec::with_capacity(chains.len() - 1);
        for chain in chains {
            if !ranks.is_empty() {
                cuts.push(ranks.len() as u32);
            }
            ranks.extend(chain);
        }
        Ok(Self::Split(Arc::new(Plan {
            ranks: ranks.into(),
            cuts: cuts.into(),
        })))
    }
}

/// All arrivals are ordered. Each of the two interleaved subsequences
/// also has ordered departures. The departure prefix maximum at i is
/// therefore the larger of the clocks at i and i - 1.
fn interleaved(
    stops: usize,
    trips: &[TripClocks<'_>],
    cancel: &CancelToken,
) -> Result<bool, RouteError> {
    for (i, &trip) in trips.iter().enumerate() {
        cancel.check_every(i, RECORDS_PER_CHECK)?;
        let departures = trip.departures(stops);
        if departures.contains(&i32::MAX)
            || (i > 0 && (0..stops).any(|s| trips[i - 1].arrival(s) > trip.arrival(s)))
            || (i > 1 && (0..stops).any(|s| trips[i - 2].departures(stops)[s] > departures[s]))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn precedes(earlier: TripClocks<'_>, later: TripClocks<'_>, stops: usize) -> bool {
    let a = earlier.departures(stops);
    let b = later.departures(stops);
    (0..stops).all(|i| a[i] <= b[i] && earlier.arrival(i) <= later.arrival(i))
}
