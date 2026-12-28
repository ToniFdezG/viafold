//! Live state IDs for each traversed edge. Most edges have just one.

use super::{EdgeMap, NONE};
use std::collections::hash_map::Entry;

pub(super) enum Comparison {
    /// An existing state dominates the candidate, including ties.
    Reject,
    /// The candidate dominates an existing state.
    Replace,
    /// Both can lead to different optimal journeys.
    Incomparable,
}

/// Keep the usual single label inline. Only edges with competing
/// restrictions or time and distance tradeoffs need a separate list.
enum Slot {
    Single(u32),
    List(u32),
}

#[derive(Default)]
pub(super) struct Labels {
    by_edge: EdgeMap<Slot>,
    multiple: Vec<Vec<u32>>,
}

impl Labels {
    #[inline]
    pub(super) fn get(&self, edge: u32) -> Option<&[u32]> {
        match self.by_edge.get(&edge)? {
            Slot::Single(id) => Some(std::slice::from_ref(id)),
            Slot::List(row) => Some(&self.multiple[*row as usize]),
        }
    }

    /// Keep surviving IDs in insertion order. Do not compare the
    /// suffix after a rejection, even if an earlier state was removed.
    #[inline]
    pub(super) fn offer(
        &mut self,
        edge: u32,
        id: u32,
        mut compare: impl FnMut(u32) -> Comparison,
    ) -> bool {
        debug_assert_ne!(id, NONE);
        let slot = match self.by_edge.entry(edge) {
            Entry::Vacant(slot) => {
                slot.insert(Slot::Single(id));
                return true;
            }
            Entry::Occupied(slot) => slot.into_mut(),
        };
        let row = match slot {
            Slot::Single(previous) => {
                match compare(*previous) {
                    Comparison::Reject => return false,
                    Comparison::Replace => *previous = id,
                    Comparison::Incomparable => {
                        let row = self.multiple.len() as u32;
                        self.multiple.push(vec![*previous, id]);
                        *slot = Slot::List(row);
                    }
                }
                return true;
            }
            Slot::List(row) => *row,
        };

        // Compact in place. Preserve tie order without allocating or
        // looking up the same edge again in a second map.
        let list = &mut self.multiple[row as usize];
        let mut kept = 0;
        for i in 0..list.len() {
            match compare(list[i]) {
                Comparison::Reject => {
                    let end = list.len();
                    list.copy_within(i..end, kept);
                    list.truncate(kept + end - i);
                    return false;
                }
                Comparison::Replace => {}
                Comparison::Incomparable => {
                    list[kept] = list[i];
                    kept += 1;
                }
            }
        }
        list.truncate(kept);
        list.push(id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Comparison::*;

    #[test]
    fn one_label_per_edge_does_not_allocate_alternative_lists() {
        let mut labels = Labels::default();
        for edge in 0..4096 {
            assert!(labels.offer(edge, edge, |_| unreachable!()));
            assert!(!labels.offer(edge, 2, |_| Reject));
            assert!(labels.offer(edge, edge + 1, |_| Replace));
            assert_eq!(labels.get(edge), Some([edge + 1].as_slice()));
        }
        assert_eq!(labels.multiple.capacity(), 0);
    }

    #[test]
    fn time_distance_frontiers_keep_order_and_remove_stale_ids() {
        let mut labels = Labels::default();
        let data = [
            (8, 2),
            (4, 7),
            (4, 7),
            (6, 3),
            (8, 1),
            (4, 9),
            (3, 2),
            (2, 1),
            (9, 9),
        ];
        let dominates = |a: (i32, i32), b: (i32, i32)| a.0 <= b.0 && a.1 <= b.1;
        for (i, &item) in data.iter().enumerate() {
            let accepted = labels.offer(5, i as u32, |old| {
                let v = data[old as usize];
                if dominates(v, item) {
                    Reject
                } else if dominates(item, v) {
                    Replace
                } else {
                    Incomparable
                }
            });
            let expected: Vec<u32> = (0..=i)
                .filter(|&j| {
                    (0..=i).all(|k| !dominates(data[k], data[j]) || (data[k] == data[j] && k >= j))
                })
                .map(|j| j as u32)
                .collect();
            assert_eq!(expected.contains(&(i as u32)), accepted);
            assert_eq!(labels.get(5), Some(expected.as_slice()));
            assert_eq!(labels.get(6), None);
        }
    }
}
