// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Live Pareto sets and the subset eligible to board the next vehicle.
//! Arena indices remain valid through pruning and vector growth.
use super::{BitSet, Ctx, Label, Search, NONE};

#[cfg(test)]
mod tests;

impl Search {
    pub(super) fn active(&self, id: u32) -> bool {
        self.arena[id as usize].next != id
    }

    /// Read the live set without changing its order or allocating a label.
    pub(super) fn dominated(&self, ctx: &Ctx, l: &Label) -> bool {
        let mut current = self.heads[l.stop as usize];
        while current != NONE {
            let other = &self.arena[current as usize];
            debug_assert!(other.next == NONE || other.next < current);
            if ctx.dominates(other, l, &self.arena) {
                return true;
            }
            current = other.next;
        }
        false
    }

    /// Reject a dominated label, or link it into the stop's live set.
    pub(super) fn admit(&mut self, ctx: &Ctx, mut l: Label) -> Option<u32> {
        debug_assert_eq!(l.next, NONE);
        if self.dominated(ctx, &l) {
            return None;
        }
        if ctx
            .net
            .margin
            .is_some_and(|m| self.arena.len() >= m.max_labels as usize)
        {
            self.label_limit_hit = true;
            return None;
        }
        let s = l.stop as usize;
        // Never mutate the set until the candidate survives *all*
        // existing labels. Relink only survivors, newest first. Dead
        // labels stay readable by earlier itinerary back pointers.
        let id = self.arena.len() as u32;
        let mut kept = 1u64;
        let mut tail = NONE;
        let mut current = self.heads[s];
        while current != NONE {
            let other = &self.arena[current as usize];
            let next = other.next;
            if ctx.dominates(&l, other, &self.arena) {
                self.arena[current as usize].next = current;
            } else {
                if tail == NONE {
                    l.next = current;
                } else {
                    self.arena[tail as usize].next = current;
                }
                tail = current;
                kept += 1;
            }
            current = next;
        }
        if tail != NONE {
            self.arena[tail as usize].next = NONE;
        }
        self.heads[s] = id;
        self.stats.max_bag = self.stats.max_bag.max(kept);
        self.arena.push(l);
        Some(id)
    }

    /// Group without sorting (stop, ID) tuples. Access, ride and
    /// transfer labels enter `marked` in arena order. Appending them
    /// stably within each block preserves all boarding tie decisions.
    pub(super) fn mark(&mut self, marked: &[u32], routes: &[Vec<u32>], patterns: &mut BitSet) {
        debug_assert!(marked.windows(2).all(|p| p[0] < p[1]));
        for &id in &self.marked_by_stop {
            self.marked_at[self.arena[id as usize].stop as usize] = (0, 0);
        }
        // NONE denotes a counted block without an assigned start.
        for &id in marked {
            let at = &mut self.marked_at[self.arena[id as usize].stop as usize];
            at.0 = NONE;
            at.1 += 1;
        }
        patterns.clear();
        self.marked_by_stop.resize(marked.len(), NONE);
        let mut next = 0;
        for &id in marked {
            let stop = self.arena[id as usize].stop as usize;
            let (start, len) = &mut self.marked_at[stop];
            if *start == NONE {
                *start = next;
                next += *len;
                *len = 0;
                for &p in &routes[stop] {
                    patterns.set(p as usize);
                }
            }
            self.marked_by_stop[(*start + *len) as usize] = id;
            *len += 1;
        }
        debug_assert_eq!(next as usize, marked.len());
    }

    /// The range of `marked_by_stop` holding the marked labels at `stop`
    /// (some may have been dropped since: check `active`).
    pub(super) fn marked_range(&self, stop: u32) -> std::ops::Range<usize> {
        let (a, n) = self.marked_at[stop as usize];
        a as usize..(a + n) as usize
    }
}
