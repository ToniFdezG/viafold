//! Retain a bounded history of complete transfer rows when the walking
//! clock changes. One rate is current. Smaller previous rates share a
//! separate allowance. Active readers may finish after eviction.
use super::{Positions, Rate, Row, Rows};
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock, Weak};

pub(super) const PREVIOUS: usize = 4;
const BUDGET: usize = 512 * 1024;

#[derive(Debug)]
struct Resident {
    rows: Arc<Rows>,
    bytes: usize,
}

#[derive(Debug, Default)]
pub(super) struct History {
    /// Publication order. Only the newest entry is exempt from BUDGET.
    entries: VecDeque<Resident>,
    pending: Weak<Rows>,
}

impl History {
    pub(super) fn acquire(
        &mut self,
        speed: Rate,
        positions: impl FnOnce() -> Arc<Positions>,
    ) -> Arc<Rows> {
        if let Some(hit) = self.entries.iter().rev().find(|r| r.rows.speed == speed) {
            return Arc::clone(&hit.rows);
        }
        if let Some(active) = self.pending.upgrade().filter(|r| r.speed == speed) {
            return active;
        }
        let rows = Arc::new(Rows::new(speed, positions()));
        self.pending = Arc::downgrade(&rows);
        rows
    }

    /// The shared workspace installs each slot exactly once. Charge that
    /// row before releasing the workspace. A superseded or evicted reader
    /// cannot republish its view. Drop retired arrays outside the lock.
    pub(super) fn filled(&mut self, rows: &Arc<Rows>, added: usize) -> Vec<Arc<Rows>> {
        // A growing current table does not consume any history budget.
        if let Some(current) = self
            .entries
            .back_mut()
            .filter(|r| Arc::ptr_eq(&r.rows, rows))
        {
            current.bytes += added;
            return Vec::new();
        }
        if self.pending.as_ptr() == Arc::as_ptr(rows) {
            self.pending = Weak::new();
            let slots = rows.ready.capacity() * size_of::<OnceLock<Box<Row>>>();
            self.entries.push_back(Resident {
                rows: Arc::clone(rows),
                bytes: slots + added,
            });
        } else {
            let Some(entry) = self
                .entries
                .iter_mut()
                .rev()
                .find(|r| Arc::ptr_eq(&r.rows, rows))
            else {
                return Vec::new();
            };
            entry.bytes += added;
        }
        self.trim(BUDGET)
    }

    fn trim(&mut self, budget: usize) -> Vec<Arc<Rows>> {
        let mut retired = Vec::new();
        // Keep smaller clocks when a single older view cannot fit.
        let mut used = 0;
        for i in (0..self.entries.len().saturating_sub(1)).rev() {
            let bytes = self.entries[i].bytes;
            if bytes > budget {
                retired.push(self.entries.remove(i).expect("resident speed").rows);
            } else {
                used += bytes;
            }
        }
        while used > budget || self.entries.len() > PREVIOUS + 1 {
            let old = self.entries.pop_front().expect("older speed");
            used -= old.bytes;
            retired.push(old.rows);
        }
        retired
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(history: &mut History, rate: i32) -> Arc<Rows> {
        history.acquire(Rate::per_step(rate), || {
            Arc::new(Positions::new(&[true, true]))
        })
    }

    fn finish(history: &mut History, rows: &Arc<Rows>, slot: usize, pairs: usize) {
        let data = vec![(0, 1); pairs].into_boxed_slice();
        let size = size_of_val(data.as_ref());
        rows.ready[slot].set(data).unwrap();
        drop(history.filled(rows, size));
        let mut bytes = 0;
        for (i, r) in history.entries.iter().rev().enumerate() {
            let footprint = r.rows.ready.capacity() * size_of::<OnceLock<Box<Row>>>()
                + r.rows
                    .ready
                    .iter()
                    .filter_map(OnceLock::get)
                    .map(|p| size_of_val(p.as_ref()))
                    .sum::<usize>();
            assert_eq!(r.bytes, footprint);
            if i > 0 {
                bytes += footprint;
            }
        }
        assert!(bytes <= BUDGET);
        assert!(history.len() <= PREVIOUS + 1);
    }

    #[test]
    fn late_completion_cannot_replace_the_newest_table() {
        let mut h = History::default();
        let old = view(&mut h, 1001);
        let fresh = view(&mut h, 1002);
        finish(&mut h, &fresh, 0, 1);
        finish(&mut h, &old, 0, 1);
        assert_eq!(h.len(), 1);
        assert!(Arc::ptr_eq(&view(&mut h, 1002), &fresh));
        assert!(!Arc::ptr_eq(&view(&mut h, 1001), &old));
    }

    #[test]
    fn count_empty_rows_and_slot_arrays_and_evict_in_publication_order() {
        let mut h = History::default();
        let mut pinned = Vec::new();
        for n in 0..(PREVIOUS + 2) {
            let v = view(&mut h, 1001 + n as i32);
            finish(&mut h, &v, 0, 0);
            pinned.push(v);
        }
        assert_eq!(h.len(), PREVIOUS + 1);
        assert!(Arc::ptr_eq(&view(&mut h, 1002), &pinned[1]));
        finish(&mut h, &pinned[0], 1, 1);
        assert!(!Arc::ptr_eq(&view(&mut h, 1001), &pinned[0]));
        assert!(pinned[0].ready[0].get().unwrap().is_empty());
    }

    #[test]
    fn exact_budget_is_inclusive() {
        let mut h = History::default();
        let a = view(&mut h, 1001);
        let slots = a.ready.capacity() * size_of::<OnceLock<Box<Row>>>();
        let n = (BUDGET - slots) / size_of::<(u32, i32)>();
        finish(&mut h, &a, 0, n);
        let b = view(&mut h, 1002);
        finish(&mut h, &b, 0, 1);
        assert!(Arc::ptr_eq(&view(&mut h, 1001), &a));
        finish(&mut h, &a, 1, 1);
        assert_eq!(h.len(), 1);
        assert!(!Arc::ptr_eq(&view(&mut h, 1001), &a));
    }

    #[test]
    fn charge_later_growth_and_bypass_oversized_tables() {
        let mut h = History::default();
        let n = BUDGET / size_of::<(u32, i32)>();
        let a = view(&mut h, 1001);
        finish(&mut h, &a, 0, n / 2);
        let b = view(&mut h, 1002);
        finish(&mut h, &b, 0, n / 2);
        let c = view(&mut h, 1003);
        finish(&mut h, &c, 0, 1);
        // Two half-budget rows plus the directories do not fit.
        assert_eq!(h.len(), 2);
        assert!(Arc::ptr_eq(&view(&mut h, 1002), &b));
        finish(&mut h, &b, 1, n / 2);
        assert_eq!(h.len(), 1);
        assert_eq!(b.ready[0].get().unwrap().len(), n / 2);
        let d = view(&mut h, 1004);
        finish(&mut h, &d, 0, n);
        let e = view(&mut h, 1005);
        finish(&mut h, &e, 0, 1);
        assert_eq!(h.len(), 2);
        assert!(Arc::ptr_eq(&view(&mut h, 1003), &c));
        assert!(Arc::ptr_eq(&view(&mut h, 1005), &e));
    }
}
