//! Stop-to-cell durations shared by the origins of one surface.
//! Each slot belongs to a single walking policy and a complete stop
//! envelope. The first caller reserves the worst case, then returns
//! the unused space. A rejected slot uses normal propagation.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use super::Hit;
use crate::RouteError;

type Slot = OnceLock<Option<Box<[Hit]>>>;

pub(super) struct Walks {
    slots: Vec<Slot>,
    available: AtomicUsize,
    next: AtomicUsize,
    workers: usize,
}

impl Walks {
    pub(super) fn new(stops: usize, workers: usize, budget: usize) -> Option<Self> {
        let bytes = budget.checked_sub(stops.checked_mul(size_of::<Slot>())?)?;
        let mut slots = Vec::new();
        slots.try_reserve_exact(stops).ok()?;
        slots.resize_with(stops, OnceLock::new);
        Some(Self {
            slots,
            available: AtomicUsize::new(bytes / size_of::<Hit>()),
            next: AtomicUsize::new(0),
            workers,
        })
    }

    /// Start workers in different parts of the stop list so they can
    /// populate independent slots. Every worker still visits every stop.
    pub(super) fn first(&self) -> usize {
        let partition = self.next.fetch_add(1, Ordering::Relaxed) % self.workers;
        (self.slots.len() / self.workers) * partition
    }

    /// Every reader uses the same cancellation token. On interruption
    /// the initializer returns the error and publishes no partial row.
    /// A fallback search checks cancellation before visiting the stop.
    pub(super) fn get(
        &self,
        stop: usize,
        capacity: usize,
        search: impl FnOnce(&mut Vec<Hit>) -> Result<(), RouteError>,
    ) -> Result<Option<&[Hit]>, RouteError> {
        let mut status = Ok(());
        let slot = self.slots[stop].get_or_init(|| {
            self.available
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    n.checked_sub(capacity)
                })
                .ok()?;
            let mut hits = Vec::new();
            if hits.try_reserve_exact(capacity).is_err() {
                self.available.fetch_add(capacity, Ordering::Relaxed);
                return None;
            }
            status = search(&mut hits);
            if status.is_err() {
                self.available.fetch_add(capacity, Ordering::Relaxed);
                return None;
            }
            let hits = hits.into_boxed_slice();
            self.available
                .fetch_add(capacity - hits.len(), Ordering::Relaxed);
            Some(hits)
        });
        status?;
        Ok(slot.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn one_search_supplies_all_concurrent_readers() {
        let calls = AtomicUsize::new(0);
        let gate = Barrier::new(12);
        let walks = Walks::new(128, 12, 16 * 1024).unwrap();
        let hits = [
            Hit {
                cell: 17,
                seconds: 0,
            },
            Hit {
                cell: 23,
                seconds: 34,
            },
        ];
        let available = walks.available.load(Ordering::Relaxed);
        std::thread::scope(|scope| {
            for _ in 0..12 {
                scope.spawn(|| {
                    gate.wait();
                    let row = walks
                        .get(2, 35, |out| {
                            calls.fetch_add(1, Ordering::Relaxed);
                            out.extend_from_slice(&hits);
                            Ok(())
                        })
                        .unwrap();
                    assert_eq!(row, Some(hits.as_slice()));
                });
            }
        });
        assert_eq!(walks.available.load(Ordering::Relaxed), available - 2);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(
            (0..13).map(|_| walks.first()).collect::<Vec<_>>(),
            [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 0]
        );
    }

    #[test]
    fn admit_complete_rows_only_and_account_for_failed_builds() {
        let slots = 4 * size_of::<Slot>();
        assert!(Walks::new(4, 1, slots - 1).is_none());
        assert!(Walks::new(usize::MAX, 1, usize::MAX).is_none());
        let walks = Walks::new(4, 1, slots + size_of::<Hit>()).unwrap();
        assert_eq!(walks.get(0, 2, |_| panic!("over budget")).unwrap(), None);
        let hit = Hit {
            cell: 1,
            seconds: 91,
        };
        let cancelled = walks.get(1, 1, |out| {
            out.push(hit);
            Err(RouteError::Cancelled)
        });
        assert_eq!(cancelled, Err(RouteError::Cancelled));
        assert_eq!(walks.get(1, 1, |_| panic!("failed row")).unwrap(), None);
        assert_eq!(
            walks
                .get(2, 1, |out| {
                    out.push(hit);
                    Ok(())
                })
                .unwrap(),
            Some([hit].as_slice())
        );
        assert_eq!(
            walks.get(3, 1, |_| panic!("budget exhausted")).unwrap(),
            None
        );
        assert_eq!(walks.available.load(Ordering::Relaxed), 0);
    }
}
