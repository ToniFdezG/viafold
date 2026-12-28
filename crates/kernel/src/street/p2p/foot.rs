//! Time-limited foot access without turn delays. The queue retains the
//! original equal-time order and all back pointers. Only the expansions
//! that could improve an outgoing edge need to run.
use super::{EdgeMap, Router, StopIndex, LINK, NONE};
use std::collections::hash_map::Entry;

struct Visit {
    /// Best incoming edge for drawing the walk. Ties use adjacency order.
    best: u32,
    /// The first arrival followed a link and could not take another one.
    links_pending: bool,
}

#[derive(Default)]
pub(super) struct Tree(EdgeMap<Visit>);

impl Tree {
    pub(super) fn vertices(&self) -> impl ExactSizeIterator<Item = u32> + '_ {
        self.0.keys().copied()
    }

    pub(super) fn at(&self, vertex: u32) -> Option<u32> {
        self.0.get(&vertex).map(|v| v.best)
    }
}

impl Router<'_> {
    /// Seconds to a projected point from a complete walking tree.
    /// Without turn penalties the partial edge costs the same from
    /// every incoming edge at a vertex. The caller adds the connector.
    /// With penalties, inspect all incoming edges. That path already
    /// includes the connector before rounding to whole seconds.
    pub(crate) fn walk_to_split(&mut self, to: &super::Split) -> Option<i32> {
        debug_assert!(self.mode == super::Mode::Walk && !self.reverse);
        let from = self.origin_split?;
        if self.req.walk_intersections {
            return self
                .state_at_split(to)
                .map(|s| s.dur)
                .into_iter()
                .chain(self.along_segment(&from, to).map(|a| a.dur))
                .min();
        }
        let end = |v, edge: u32, distance| {
            let at = self.state_at_vertex(v)?;
            let seconds = super::end_seconds(
                distance,
                self.stair_factor(edge as usize),
                self.speed_on(edge as usize, self.mode),
            );
            Some(self.states[at as usize].dur.saturating_add(seconds))
        };
        [
            end(to.vertex0, to.edge, to.distance0_mm),
            end(to.vertex1, to.edge + 1, to.distance1_mm),
            self.along_segment(&from, to).map(|a| a.dur),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Walking without turn delays has a fixed nonnegative cost per
    /// directed edge. With no distance cap, the first eligible expansion
    /// minimizes the time through that edge. Keep every accepted edge
    /// in queue order, including ties that influence future back pointers.
    pub(super) fn walk_stops(
        &mut self,
        stops: &StopIndex,
        origin_pair: u32,
        cancel: &crate::CancelToken,
    ) {
        let net = self.net;
        let mut tree = Tree::default();
        let mut polled = 0usize;
        while let Some((_, id)) = self.queue.poll() {
            polled += 1;
            if polled.is_multiple_of(1024) && cancel.is_cancelled() {
                return;
            }
            let s = self.states[id as usize].clone();
            debug_assert!(s.back_edge >= 0 && s.credit == 0 && s.tr == NONE);
            // The two partial-edge seeds are the only initial labels.
            if s.back == NONE && self.state_at_edge(s.back_edge as u32) != Some(id) {
                continue;
            }
            let restricted = s.back != NONE && net.edge_flags[s.back_edge as usize] & LINK != 0;
            let links_only = match tree.0.entry(s.vertex) {
                Entry::Vacant(slot) => {
                    slot.insert(Visit {
                        best: id,
                        links_pending: restricted,
                    });
                    if let Some(stop) = stops.at(s.vertex) {
                        self.stops_order.push(stop);
                        self.stops.insert(stop, s.dur);
                    }
                    false
                }
                Entry::Occupied(mut slot) => {
                    let visit = slot.get_mut();
                    let prev = &self.states[visit.best as usize];
                    debug_assert!(prev.dur <= s.dur);
                    if s.dur == prev.dur && s.back_edge < prev.back_edge {
                        // Both adjacency directions are in edge ID order.
                        visit.best = id;
                    }
                    if !visit.links_pending || restricted {
                        continue;
                    }
                    visit.links_pending = false;
                    true
                }
            };
            for e in net.edges(s.vertex as usize, self.reverse) {
                if links_only && net.edge_flags[e as usize] & LINK == 0 {
                    continue;
                }
                let Some(next) = self.traverse_with(&s, id, e as usize, self.req.lts) else {
                    continue;
                };
                if next.dur >= self.time_limit || (e / 2 == origin_pair && !self.admit(&next)) {
                    continue;
                }
                let dur = next.dur;
                let next_id = self.push_state(next);
                self.queue.offer((dur, next_id));
            }
        }
        self.walk_tree = Some(tree);
    }
}

#[cfg(test)]
mod tests;
