//! Departure order belongs to one immutable layer and one set of running
//! services. A route filter can exclude a whole pattern, never a subset of
//! its trips. Every reader that includes a pattern sees the same ranks.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// Like the journey service index, keep a single calendar and at most
// 16 MiB of payload. A reader can finish using an evicted column.
const INDEX_BYTES: usize = 16 * 1024 * 1024;

type Entry = (i32, u32);
type Column = OnceLock<Box<[Entry]>>;

#[derive(Clone, Debug)]
pub(super) enum Order {
    Natural,
    Indexed(Arc<[Column]>),
    Scan,
}

#[derive(Default, Debug)]
pub(in crate::transit) struct OrderCache(Mutex<Option<Arc<Calendar>>>);

// Layers are cloned before applying scenarios, predictions and neighbouring
// service days. Never carry a column across that boundary.
impl Clone for OrderCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Debug, Default)]
pub(super) struct Calendar {
    active: Box<[bool]>,
    patterns: usize,
    entries: OnceLock<Box<[OnceLock<Order>]>>,
    remaining: AtomicUsize,
}

impl OrderCache {
    pub(super) fn calendar(&self, active: &[bool], patterns: usize) -> Arc<Calendar> {
        let directory = patterns.saturating_mul(size_of::<OnceLock<Order>>());
        let Some(remaining) =
            INDEX_BYTES.checked_sub(directory.saturating_add(size_of_val(active)))
        else {
            // A zero-size directory uses the ordinary scan for every crossing.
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
    /// Validate the selection before calling. The directory is initialized
    /// outside the cache lock. Reserve space for every possible boarding on
    /// the pattern, but build a column only when a search actually uses it.
    pub(super) fn order(
        &self,
        pattern: usize,
        stops: usize,
        trips: usize,
        overtakes: impl FnOnce() -> bool,
    ) -> Order {
        let entries = self
            .entries
            .get_or_init(|| (0..self.patterns).map(|_| OnceLock::new()).collect());
        let Some(entry) = entries.get(pattern) else {
            return if overtakes() {
                Order::Scan
            } else {
                Order::Natural
            };
        };
        entry
            .get_or_init(|| {
                if !overtakes() {
                    return Order::Natural;
                }
                let bytes = size_of::<Column>()
                    .saturating_add(trips.saturating_mul(size_of::<Entry>()))
                    .saturating_mul(stops);
                // OnceLock publishes the contents. This counter only limits space.
                if self
                    .remaining
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                        n.checked_sub(bytes)
                    })
                    .is_err()
                {
                    return Order::Scan;
                }
                Order::Indexed((0..stops).map(|_| OnceLock::new()).collect())
            })
            .clone()
    }
}

impl Order {
    /// The caller already checked that the current vehicle, if any, can
    /// still be boarded. Keep selection order for simultaneous departures.
    #[inline]
    pub(super) fn first<T>(
        &self,
        pos: usize,
        earliest: i32,
        current: Option<usize>,
        trips: &[T],
        departure: impl Fn(&T) -> i32,
    ) -> Option<usize> {
        match self {
            Self::Natural => {
                if let Some(mut rank) = current {
                    while rank > 0 && departure(&trips[rank - 1]) > earliest {
                        rank -= 1;
                    }
                    return Some(rank);
                }
                let rank = trips.partition_point(|trip| departure(trip) <= earliest);
                (departure(trips.get(rank)?) < i32::MAX).then_some(rank)
            }
            Self::Indexed(columns) => {
                let sorted = columns[pos].get_or_init(|| {
                    let mut times: Box<[_]> = trips
                        .iter()
                        .enumerate()
                        .map(|(rank, trip)| (departure(trip), rank as u32))
                        .collect();
                    times.sort_unstable();
                    times
                });
                let rank = sorted.partition_point(|&(time, _)| time <= earliest);
                let &(time, original) = sorted.get(rank)?;
                (time < i32::MAX).then_some(original as usize)
            }
            Self::Scan => {
                let mut best = None;
                let mut first = i32::MAX;
                for (rank, trip) in trips.iter().enumerate() {
                    let time = departure(trip);
                    if earliest < time && time < first {
                        best = Some(rank);
                        first = time;
                    }
                }
                best
            }
        }
    }
}
