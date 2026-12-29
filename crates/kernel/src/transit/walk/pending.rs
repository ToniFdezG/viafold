//! A monotone queue for whole seconds below the 16-bit unreachable marker.
//! The full-range walk uses the same radix heap as the street router.

use crate::street::router::RadixHeap;

pub(super) trait Pending: Default {
    fn begin(&mut self, _radius: i32) {}
    fn push(&mut self, time: i32, edge: u32);
    fn pop(&mut self) -> Option<(i32, u32)>;
    fn clear(&mut self);
}

impl Pending for RadixHeap {
    fn push(&mut self, time: i32, edge: u32) {
        RadixHeap::push(self, time, edge);
    }

    fn pop(&mut self) -> Option<(i32, u32)> {
        RadixHeap::pop(self)
    }

    fn clear(&mut self) {
        RadixHeap::clear(self);
    }
}

/// Each possible second has a stack. Equal keys leave in reverse
/// insertion order, including after a pop and further expansions.
/// All stacks share a pool sized by simultaneous pending entries.
/// Indices are one-based so zero means the end of a chain.
#[derive(Default)]
pub(super) struct Seconds {
    heads: Vec<usize>,
    entries: Vec<Entry>,
    free: usize,
    size: usize,
    now: usize,
}

struct Entry {
    edge: u32,
    next: usize,
}

impl Pending for Seconds {
    fn begin(&mut self, radius: i32) {
        assert!((0..i32::from(u16::MAX)).contains(&radius));
        let seconds = radius as usize + 1;
        if seconds > self.heads.capacity() {
            self.heads.reserve_exact(seconds - self.heads.len());
        }
        self.heads.resize(seconds, 0);
    }

    #[inline]
    fn push(&mut self, time: i32, edge: u32) {
        debug_assert!(time as usize >= self.now);
        let head = &mut self.heads[time as usize];
        let entry = Entry { edge, next: *head };
        if self.free == 0 {
            self.entries.push(entry);
            *head = self.entries.len();
        } else {
            let slot = self.free;
            let old = std::mem::replace(&mut self.entries[slot - 1], entry);
            self.free = old.next;
            *head = slot;
        }
        self.size += 1;
    }

    #[inline]
    fn pop(&mut self) -> Option<(i32, u32)> {
        if self.size == 0 {
            return None;
        }
        // No subsequent insertion can precede this second. Stop at
        // the last item even when most of the horizon is unused.
        while self.heads[self.now] == 0 {
            self.now += 1;
        }
        let slot = self.heads[self.now];
        let entry = &mut self.entries[slot - 1];
        self.heads[self.now] = entry.next;
        entry.next = self.free;
        self.free = slot;
        self.size -= 1;
        Some((self.now as i32, entry.edge))
    }

    fn clear(&mut self) {
        if self.size != 0 {
            self.heads.fill(0);
        }
        self.entries.clear();
        self.size = 0;
        self.free = 0;
        self.now = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn pushes_after_pops_preserve_seconds_and_reverse_insertion_order() {
        let mut queue = Seconds::default();
        for last in [1, 60, 1200, 7199, i32::from(u16::MAX) - 1, 0] {
            let mut reference = BTreeMap::<i32, Vec<u32>>::new();
            let mut next = 0;
            queue.begin(last);
            for edge in 0..8192_u32 {
                // Add ties, long jumps and consecutive arrivals without
                // ever inserting before a previously popped key.
                let offset = match edge % 4 {
                    0 => 0,
                    1 => 1,
                    2 => last,
                    _ => (edge % 503) as i32,
                };
                let time = (next + offset).min(last);
                reference.entry(time).or_default().push(edge);
                queue.push(time, edge);
                if edge % 5 != 0 {
                    let mut first = reference.first_entry().unwrap();
                    next = *first.key();
                    let expected = first.get_mut().pop().unwrap();
                    if first.get().is_empty() {
                        first.remove_entry();
                    }
                    assert_eq!(queue.pop(), Some((next, expected)));
                }
            }
            for (time, stack) in reference {
                for edge in stack.into_iter().rev() {
                    assert_eq!(queue.pop(), Some((time, edge)));
                }
            }
            assert_eq!(queue.pop(), None);
            queue.clear();
        }
    }

    #[test]
    fn the_pool_follows_pending_entries_and_discards_an_interrupted_search() {
        let mut queue = Seconds::default();
        queue.begin(65_534);
        queue.push(65_534, 1);
        for time in 0..65_534 {
            queue.push(time, 2);
            assert_eq!(queue.pop(), Some((time, 2)));
        }
        assert_eq!(queue.entries.len(), 2);
        queue.clear();
        queue.begin(1);
        queue.push(0, 3);
        assert_eq!(queue.pop(), Some((0, 3)));
        assert_eq!(queue.pop(), None);
        queue.clear();
        queue.begin(65_534);
        queue.push(65_534, 4);
        assert_eq!(queue.pop(), Some((65_534, 4)));
        assert_eq!(queue.pop(), None);
    }
}
