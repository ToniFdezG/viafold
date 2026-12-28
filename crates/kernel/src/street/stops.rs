//! Reverse lookup for street searches reaching transit stops.

use std::collections::HashMap;

/// Stop vertices normally form a short interval at the end of the
/// street graph. A modified graph may instead scatter them among the
/// original vertices. In both cases scratch space scales with stops.
pub(crate) enum StopIndex {
    Span { first: u32, ids: Vec<i32> },
    Sparse(HashMap<u32, u32>),
}

impl StopIndex {
    pub(crate) fn new(vertices: &[i32], include: impl Fn(usize) -> bool) -> Self {
        let linked = vertices.iter().copied().filter(|&v| v >= 0);
        let Some(first) = linked.clone().min() else {
            return Self::Span {
                first: 0,
                ids: Vec::new(),
            };
        };
        let span = (linked.max().unwrap() - first) as usize + 1;
        let entries = vertices.iter().enumerate().filter_map(|(stop, &vertex)| {
            (vertex >= 0 && include(stop)).then_some((vertex as u32, stop as u32))
        });
        // Allow up to three intervening street vertices per stop before
        // switching to a sparse map. Never allocate by the largest ID.
        if span > vertices.len().saturating_mul(4) {
            return Self::Sparse(entries.collect());
        }
        let first = first as u32;
        let mut ids = vec![-1; span];
        for (vertex, stop) in entries {
            ids[(vertex - first) as usize] = stop as i32;
        }
        Self::Span { first, ids }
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

#[cfg(test)]
mod tests {
    use super::*;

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
