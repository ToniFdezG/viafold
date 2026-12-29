//! Lower bounds for pruning. Every usable transfer on an
//! alternate clock is a directed walk within the physical distance cap.
//! Price each station link at zero, retain all reachable platforms and
//! charge only outdoor millimetres. The forward scan can reject a whole
//! row, but only the speed-specific row can supply an actual transfer.
use super::{Row, Transfers, View};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

const MAX_BYTES: usize = 2 * 1024 * 1024;
pub(super) type Slot = OnceLock<Option<Bound>>;

#[derive(Debug)]
pub(super) struct Bound {
    row: Box<Row>,
    stops: usize,
}

#[derive(Debug)]
pub(super) struct Lower {
    slots: Box<[Slot]>,
    left: AtomicUsize,
}

impl Lower {
    pub(super) fn new(count: usize, budget: usize) -> Self {
        let footprint = count.saturating_mul(size_of::<Slot>());
        let count = if footprint <= budget { count } else { 0 };
        Self {
            slots: (0..count).map(|_| Slot::new()).collect(),
            left: AtomicUsize::new(budget.saturating_sub(footprint)),
        }
    }

    fn keep(&self, row: Vec<(u32, i32)>, stops: usize) -> Option<Bound> {
        let bytes = size_of_val(row.as_slice());
        self.left
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(bytes)
            })
            .ok()?;
        Some(Bound {
            row: row.into_boxed_slice(),
            stops,
        })
    }
}

impl Transfers {
    /// Return a complete optimistic row only when exact pricing would
    /// require a new search. Never populate a cache just for this check.
    #[inline]
    pub(crate) fn unpriced_bounds(&self, stop: usize) -> Option<&Row> {
        let view = self.view.as_ref()?;
        let at = view.rows.positions.get(stop)?;
        if view.rows.ready.get(at)?.get().is_some() {
            return None;
        }
        Some(&view.bound(at)?.row)
    }

    /// If any marked origin needed an exact row, a new rate must
    /// rebuild the reverse table. Inspect only after both passes.
    pub(crate) fn common_lower_bounds(&self) -> bool {
        let Some(view) = &self.view else {
            return true;
        };
        view.cache.lower.get().is_some_and(|lower| {
            lower.slots.len() == view.rows.ready.len()
                && lower
                    .slots
                    .iter()
                    .all(|slot| !matches!(slot.get(), Some(None)))
        })
    }

    /// A complete superset is a valid lower bound. If retaining a row
    /// would exceed the graph's budget, use the exact row for this speed.
    pub(crate) fn lower_bound_row(&self, stop: usize) -> Option<&Row> {
        if let Some(view) = &self.view {
            if let Some(at) = view.rows.positions.get(stop) {
                let lower = view
                    .cache
                    .lower
                    .get_or_init(|| Lower::new(view.rows.ready.len(), MAX_BYTES));
                if let Some(slot) = lower.slots.get(at) {
                    if slot.get().is_none() {
                        view.prepare_lower(stop, slot, lower)?;
                    }
                    if let Some(bound) = slot.get()?.as_ref() {
                        return Some(&bound.row);
                    }
                }
            }
        }
        self.row(stop)
    }
}

impl View {
    fn bound(&self, at: usize) -> Option<&Bound> {
        self.cache.lower.get()?.slots.get(at)?.get()?.as_ref()
    }

    pub(super) fn stop_bound(&self, stop: usize) -> Option<usize> {
        let at = self.rows.positions.get(stop)?;
        Some(self.bound(at)?.stops)
    }

    #[cold]
    fn prepare_lower(&self, stop: usize, slot: &Slot, lower: &Lower) -> Option<()> {
        let mut guard = self.work.acquire(&self.cancel, slot)?;
        if slot.get().is_some() {
            return Some(());
        }
        if lower.left.load(Ordering::Relaxed) < size_of::<(u32, i32)>() {
            slot.get_or_init(|| None);
            return Some(());
        }
        let vertex = self.cache.vertices[stop];
        let (row, stops) = if vertex < 0 {
            (Vec::new(), 0)
        } else {
            self.builder(&mut guard).lower_bounds(
                &self.net,
                stop,
                vertex as u32,
                &self.cache.patterns,
            )
        };
        if self.cancel.is_cancelled() {
            return None;
        }
        slot.get_or_init(|| lower.keep(row, stops));
        Some(())
    }
}
