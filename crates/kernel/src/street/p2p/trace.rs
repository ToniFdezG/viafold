//! Save only the union of paths to eligible platforms. A replay can
//! draw those legs and rule out a direct walk. It cannot run a new search.
use super::{Mode, Router, Split, St, NONE};
use std::mem::{size_of, size_of_val};
use std::sync::Arc;

/// Foot searches have no turn restrictions, switch of mode or heuristic.
/// The entry limit keeps a compact parent index well below u16::MAX.
struct Step {
    vertex: u32,
    back_edge: i32,
    dur: i32,
    dist: i32,
    back: u16,
    credit: u16,
}

impl Step {
    fn save(s: &St, ids: &[u32]) -> Option<Self> {
        if s.mode != Mode::Walk || s.tr != NONE {
            return None;
        }
        let back = if s.back == NONE {
            u16::MAX
        } else {
            u16::try_from(ids[s.back as usize]).ok()?
        };
        Some(Self {
            vertex: s.vertex,
            back_edge: s.back_edge,
            dur: s.dur,
            dist: s.dist,
            back,
            credit: s.credit,
        })
    }

    fn state(&self) -> St {
        St {
            vertex: self.vertex,
            back_edge: self.back_edge,
            dur: self.dur,
            dist: self.dist,
            back: if self.back == u16::MAX {
                NONE
            } else {
                u32::from(self.back)
            },
            credit: self.credit,
            mode: Mode::Walk,
            tr: NONE,
        }
    }
}

#[cfg_attr(test, derive(Default))]
pub(crate) struct Trace {
    states: Box<[Step]>,
    terminals: Box<[(u32, u32)]>,
    pub(super) area: Option<super::WalkArea>,
}

impl Trace {
    /// Each state has a single parent created before it. Reassign IDs in
    /// that order so two platforms that share a prefix store it once.
    pub(crate) fn capture(
        walk: &Router,
        vertices: impl Iterator<Item = i32>,
        budget: usize,
    ) -> Option<Self> {
        debug_assert_eq!(walk.mode, Mode::Walk);
        // Keep the temporary ID map at or below 256 KiB. Large trees
        // still run in full and simply bypass retention.
        if walk.states.len() > 65_536 {
            return None;
        }
        let mut ids = vec![NONE; walk.states.len()];
        let mut terminals = Vec::new();
        let mut kept = 0;
        for v in vertices {
            let v = u32::try_from(v).ok()?;
            let last = walk.state_at_vertex(v)?;
            terminals.push((v, last));
            let mut id = last;
            while id != NONE && ids[id as usize] == NONE {
                ids[id as usize] = 0;
                kept += 1;
                id = walk.states[id as usize].back;
            }
        }
        let base = kept * size_of::<Step>() + size_of_val(terminals.as_slice());
        if base > budget || kept > usize::from(u16::MAX) {
            return None;
        }
        let area = if walk.reverse {
            None
        } else {
            if base + size_of::<super::WalkArea>() > budget {
                return None;
            }
            Some(super::WalkArea::from_access(walk, 0)?)
        };
        let mut states = Vec::with_capacity(kept);
        for (i, s) in walk.states.iter().enumerate() {
            if ids[i] == NONE {
                continue;
            }
            let copy = Step::save(s, &ids)?;
            ids[i] = states.len() as u32;
            states.push(copy);
        }
        for (_, last) in &mut terminals {
            *last = ids[*last as usize];
        }
        terminals.sort_unstable();
        Some(Self {
            states: states.into_boxed_slice(),
            terminals: terminals.into_boxed_slice(),
            area,
        })
    }

    pub(crate) fn payload(&self) -> usize {
        size_of_val(self.states.as_ref())
            + size_of_val(self.terminals.as_ref())
            + self.area.as_ref().map_or(0, size_of_val)
    }

    pub(crate) fn restore(self: &Arc<Self>, walk: &mut Router, split: Split) {
        walk.origin_split = Some(split);
        walk.states = self.states.iter().map(Step::state).collect();
        walk.replay = Some(Arc::clone(self));
    }

    pub(super) fn at(&self, vertex: u32) -> Option<u32> {
        self.terminals
            .binary_search_by_key(&vertex, |p| p.0)
            .ok()
            .map(|i| self.terminals[i].1)
    }
}

impl Router<'_> {
    /// A replay indicates recent use of the same endpoint.
    pub(crate) fn replayed(&self) -> bool {
        self.replay.is_some()
    }

    /// A replay can exclude only vertices outside the complete tree's
    /// original extent. An extra match simply runs the direct search.
    pub(crate) fn may_reach_vertex(&self, v: u32) -> bool {
        debug_assert!(!self.reverse);
        self.replay.as_ref().map_or_else(
            || self.state_at_vertex(v).is_some(),
            |trace| trace.area.is_none_or(|area| area.contains(self.net, v)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::street::{
        link::find_split,
        p2p::{Req, StopIndex},
    };
    use crate::{BuildOptions, CancelToken};

    fn path(walk: &Router, vertex: u32) -> Vec<St> {
        let last = walk.state_at_vertex(vertex).unwrap();
        walk.path(last)
            .into_iter()
            .map(|id| {
                let mut s = walk.states[id as usize].clone();
                // The compact tree has new state IDs. Compare the full chain in order.
                s.back = NONE;
                s
            })
            .collect()
    }

    #[test]
    fn replay_keeps_shared_prefixes_and_the_direct_walk_test() {
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[],
            &BuildOptions::default(),
        )
        .unwrap();
        let net = graph.street();
        let vertices: Vec<_> = (0..net.n_vertices() as i32).collect();
        let stops = StopIndex::new(&vertices, |_| true);
        let split = find_split(net, 38.9, -77.0492, Mode::Walk, &mut Vec::new()).unwrap();
        for turns in [false, true] {
            for reverse in [false, true] {
                let mut req = Req::new(4.5, 12., 2);
                req.walk_intersections = turns;
                let make = || {
                    let mut r = Router::new(net, Mode::Walk, req, reverse);
                    r.stop_search(&stops);
                    r.time_limit = 1801;
                    r
                };
                let mut original = make();
                if reverse {
                    assert!(original.set_egress_origin(split));
                } else {
                    original.set_origin_split(split);
                }
                original.route(&CancelToken::new());
                if !reverse {
                    // Keeping no platform paths only needs the original
                    // edge and four fixed-point extrema, independent of
                    // how many off-path vertices were visited.
                    let limit = 5 * size_of::<u32>();
                    let compact = Trace::capture(&original, std::iter::empty(), limit).unwrap();
                    assert_eq!(compact.payload(), limit);
                    assert!(Trace::capture(&original, std::iter::empty(), limit - 1).is_none());
                }
                let selected: Vec<_> = original
                    .stops_order
                    .iter()
                    .rev()
                    .take(3)
                    .map(|&v| v as i32)
                    .collect();
                assert_eq!(selected.len(), 3);
                let capture = |limit| Trace::capture(&original, selected.iter().copied(), limit);
                let trace = Arc::new(capture(usize::MAX).unwrap());
                assert!(capture(trace.payload()).is_some());
                assert!(capture(trace.payload() - 1).is_none());
                assert!(Trace::capture(&original, [-1].into_iter(), usize::MAX).is_none());
                let mut replay = make();
                trace.restore(&mut replay, split);
                assert!(replay.states.len() < original.states.len());
                if !reverse {
                    let before = super::super::WalkArea::from_access(&original, 1800).unwrap();
                    let after = super::super::WalkArea::from_access(&replay, 1800).unwrap();
                    assert!(super::super::WalkArea::from_access(&replay, 1801).is_none());
                    assert!(after.possible(net, &split));
                    for y in 0..=10 {
                        for x in 0..=10 {
                            let target = find_split(
                                net,
                                38.9 + f64::from(y) * 0.001,
                                -77.05 + f64::from(x) * 0.002,
                                Mode::Walk,
                                &mut Vec::new(),
                            )
                            .unwrap();
                            assert_eq!(before.possible(net, &target), after.possible(net, &target));
                        }
                    }
                }
                for &v in &vertices {
                    let id = v as u32;
                    if selected.contains(&v) {
                        assert_eq!(path(&original, id), path(&replay, id));
                    } else {
                        assert!(replay.state_at_vertex(id).is_none());
                    }
                    if !reverse {
                        assert!(!original.may_reach_vertex(id) || replay.may_reach_vertex(id));
                    }
                }
            }
        }
    }
}
