//! Reverse lookup for street searches reaching transit stops.

use std::collections::HashMap;

/// Stop vertices normally form a short interval at the end of the
/// street graph. A modified graph may instead scatter them among the
/// original vertices. In both cases scratch space scales with stops.
#[derive(Debug)]
pub(crate) enum StopIndex {
    Span { first: u32, ids: Vec<i32> },
    Sparse(HashMap<u32, u32>),
}

impl StopIndex {
    pub(crate) fn new(vertices: &[i32], include: impl Fn(usize) -> bool) -> Self {
        Self::build(vertices, include, |_, _| {})
    }

    fn build(
        vertices: &[i32],
        include: impl Fn(usize) -> bool,
        mut displaced: impl FnMut(usize, u32),
    ) -> Self {
        let linked = vertices.iter().copied().filter(|&v| v >= 0);
        let Some(first) = linked.clone().min() else {
            return Self::Span {
                first: 0,
                ids: Vec::new(),
            };
        };
        let span = (linked.max().unwrap() - first) as usize + 1;
        // Allow up to three intervening street vertices per stop before
        // switching to a sparse map. Never allocate by the largest ID.
        let mut index = if span > vertices.len().saturating_mul(4) {
            Self::Sparse(HashMap::new())
        } else {
            Self::Span {
                first: first as u32,
                ids: vec![-1; span],
            }
        };
        for (stop, &v) in vertices.iter().enumerate() {
            if v < 0 || !include(stop) {
                continue;
            }
            let vertex = v as u32;
            let old = match &mut index {
                Self::Sparse(map) => map.insert(vertex, stop as u32),
                Self::Span { first, ids } => {
                    let old = std::mem::replace(&mut ids[(vertex - *first) as usize], stop as i32);
                    (old >= 0).then_some(old as u32)
                }
            };
            if let Some(other) = old {
                displaced(stop, other);
            }
        }
        index
    }

    #[inline]
    pub(crate) fn at(&self, vertex: u32) -> Option<u32> {
        match self {
            Self::Span { first, ids } => {
                let offset = vertex.checked_sub(*first)?;
                let &id = ids.get(offset as usize)?;
                (id >= 0).then_some(id as u32)
            }
            Self::Sparse(map) => map.get(&vertex).copied(),
        }
    }
}

/// All stops on a vertex. Allocate a chain only if at least two stops
/// actually share a street attachment.
#[derive(Debug)]
pub(crate) struct StopChains {
    head: StopIndex,
    next: Vec<u32>,
}

impl StopChains {
    pub(crate) fn new(vertices: &[i32]) -> Self {
        let mut next = Vec::new();
        let head = StopIndex::build(
            vertices,
            |_| true,
            |stop, old| {
                if next.is_empty() {
                    next.resize(vertices.len(), u32::MAX);
                }
                next[stop] = old;
            },
        );
        Self { head, next }
    }
    #[inline]
    pub(crate) fn at(&self, vertex: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(self.head.at(vertex), |&s| {
            self.next
                .get(s as usize)
                .copied()
                .filter(|&n| n != u32::MAX)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_retain_all_shared_stops_without_a_city_sized_table() {
        for vertices in [
            vec![],
            vec![-1, -1],
            vec![1_000_000, 1_000_001, -1, 1_000_002],
            vec![1_000_001, 1_000_000, 1_000_001, -1, 1_000_001, 1_000_000],
            vec![i32::MAX, 0, 0, i32::MAX, -1, 17, 0],
        ] {
            let chains = StopChains::new(&vertices);
            let mut shared = false;
            for v in [
                0,
                1,
                17,
                999999,
                1000000,
                1000001,
                1000002,
                1000003,
                i32::MAX as u32,
                u32::MAX,
            ] {
                let expected: Vec<_> = vertices
                    .iter()
                    .enumerate()
                    .rev()
                    .filter_map(|(i, &id)| (id >= 0 && id as u32 == v).then_some(i as u32))
                    .collect();
                assert_eq!(chains.at(v).collect::<Vec<_>>(), expected);
                shared |= expected.len() > 1;
            }
            assert_eq!(chains.next.is_empty(), !shared);
            if let StopIndex::Span { ids, .. } = chains.head {
                assert!(ids.len() <= vertices.len() * 4);
            }
        }
    }

    #[test]
    fn only_eligible_stops_occupy_the_index() {
        for vertices in [
            vec![],
            vec![-1, -1],
            vec![1_000_004, -1, 1_000_002, 1_000_003, 1_000_001],
            vec![0, -1, 1_000_002, 3, i32::MAX],
        ] {
            let index = StopIndex::new(&vertices, |stop| stop != 3);
            if let StopIndex::Span { ids, .. } = &index {
                assert!(ids.len() <= vertices.len() * 4);
            }
            for v in [
                0,
                3,
                1_000_000,
                1_000_001,
                1_000_002,
                1_000_003,
                1_000_004,
                1_000_005,
                i32::MAX as u32,
                u32::MAX,
            ] {
                let expected = vertices.iter().enumerate().find_map(|(stop, &id)| {
                    (id >= 0 && stop != 3 && id as u32 == v).then_some(stop as u32)
                });
                assert_eq!(index.at(v), expected, "{vertices:?} at {v}");
            }
        }
    }
}
