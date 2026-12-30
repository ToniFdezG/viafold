// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! A worker reuses the storage of a reached stop in the next draw.
//! Only the position of a stop in the current draw gives its lists.

use super::{fare_better_or_equal, Entry};
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};

/// Board from the best states. Walk and report final times only
/// from states that have just left a vehicle.
#[derive(Default)]
pub(super) struct Bag {
    pub(super) stop: u32,
    pub(super) best: Vec<Entry>,
    pub(super) alightings: Vec<Entry>,
}

/// One index per stop, two lists per reached stop. A single worker
/// owns these buffers until the end of its matrix call.
#[derive(Default)]
pub(in crate::transit) struct Bags {
    index: Vec<u32>,
    ordered: Vec<Bag>,
    used: usize,
}

impl Bags {
    const MISSING: u32 = u32::MAX;

    pub(super) fn prepare(&mut self, stops: usize) {
        if self.index.len() != stops {
            *self = Self {
                index: vec![Self::MISSING; stops],
                ..Self::default()
            };
        }
    }

    /// The order of first insertion also fixes tie order in the next round.
    pub(super) fn active(&self) -> &[Bag] {
        &self.ordered[..self.used]
    }

    /// Transfer origins are a snapshot of stops already reached on board.
    pub(super) fn alightings(&self, stop: usize) -> &[Entry] {
        &self.ordered[self.index[stop] as usize].alightings
    }

    /// Clear both lists and the corresponding slice of the previous
    /// round. An interrupted reset can safely restart at the first slot.
    pub(super) fn reset(
        &mut self,
        ranges: &mut [(u32, u32)],
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        for (i, bag) in self.ordered[..self.used].iter_mut().enumerate() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            let stop = bag.stop as usize;
            clear(&mut bag.best);
            clear(&mut bag.alightings);
            self.index[stop] = Self::MISSING;
            ranges[stop] = (0, 0);
        }
        self.used = 0;
        Ok(())
    }

    /// Check both lists independently. A preceding walk may have
    /// displaced one state without changing the alightings.
    #[inline]
    pub(super) fn add(&mut self, stop: u32, entry: Entry, off_vehicle: bool) -> bool {
        let slot = self.index[stop as usize];
        let bag = if slot == Self::MISSING {
            self.first_visit(stop)
        } else {
            &mut self.ordered[slot as usize]
        };
        let best = list_add(&mut bag.best, entry);
        let ridden = off_vehicle && list_add(&mut bag.alightings, entry);
        best || ridden
    }

    fn first_visit(&mut self, stop: u32) -> &mut Bag {
        let slot = self.used;
        // The graph uses u32 stop IDs. Each stop can take only one slot.
        self.index[stop as usize] = slot as u32;
        self.used += 1;
        if slot == self.ordered.len() {
            // Double up to the number of stops, keeping the old lists.
            if slot == self.ordered.capacity() {
                let more = slot.max(1).min(self.index.len() - slot);
                self.ordered.reserve_exact(more);
            }
            self.ordered.push(Bag::default());
        }
        let bag = &mut self.ordered[slot];
        bag.stop = stop;
        bag
    }
}

/// Keep room for the first two incomparable entries. Release larger
/// allocations so one large frontier cannot inflate every slot.
fn clear(list: &mut Vec<Entry>) {
    if list.capacity() > 2 {
        *list = Vec::new();
    } else {
        list.clear();
    }
}

/// Keep the survivors in insertion order. An earlier state wins a tie.
/// On refusal preserve the whole unexamined suffix, including when
/// some preceding states disappeared. This also handles fare arithmetic
/// for which dominance need not be transitive.
#[inline(always)]
fn list_add(list: &mut Vec<Entry>, new: Entry) -> bool {
    let n = list.len();
    let mut w = 0;
    for r in 0..n {
        let old = list[r];
        if fare_better_or_equal(&old, &new) {
            if w != r {
                list.copy_within(r..n, w);
                list.truncate(n - (r - w));
            }
            return false;
        }
        if !fare_better_or_equal(&new, &old) {
            if w != r {
                list[w] = old;
            }
            w += 1;
        }
    }
    list.truncate(w);
    // Avoid allocating several entries for the first accepted state.
    if list.len() == list.capacity() {
        list.reserve_exact(list.len().max(1));
    }
    list.push(new);
    true
}

#[cfg(test)]
mod tests;
