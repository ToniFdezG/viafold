//! Direct walks and bicycle rides with edge-independent turn costs.

use super::{EdgeMap, Mode, Router, Split, St, LINK, NONE};
use crate::CancelToken;

impl Router<'_> {
    /// A link cannot immediately follow a link. A seed is a partial
    /// street, so it has no such restriction.
    fn via_link(&self, s: &St) -> usize {
        usize::from(s.back != NONE && self.net.edge_flags[s.back_edge as usize] & LINK != 0)
    }

    /// The cost of the next edge depends only on the request, that edge
    /// and whether the previous step was a connector. A bicycle can
    /// resume riding or dismount at any vertex. With no distance cap or
    /// turn penalties, two arrival times suffice. Keep all winning
    /// incoming edges at the destination for the usual split tie rules.
    pub(super) fn direct_vertices(&mut self, d: Split, limit: i32, cancel: &CancelToken) {
        debug_assert!(matches!(self.mode, Mode::Walk | Mode::Bicycle));
        debug_assert!(!self.reverse && self.origin_split.is_some());
        let mut labels: EdgeMap<[u32; 2]> = EdgeMap::default();
        for (i, s) in self.states.iter().enumerate() {
            let at = &mut labels.entry(s.vertex).or_insert([NONE; 2])[0];
            if *at == NONE || self.states[*at as usize].dur > s.dur {
                *at = i as u32;
            }
        }
        let at_end = |v| v == d.vertex0 || v == d.vertex1;
        let mut polled = 0usize;
        while let Some((key, id)) = self.queue.poll() {
            if key > self.best_at_dest || key >= limit {
                break;
            }
            polled += 1;
            if polled.is_multiple_of(1024) && cancel.is_cancelled() {
                return;
            }
            let s = self.states[id as usize].clone();
            let via = self.via_link(&s);
            if labels[&s.vertex][via] != id {
                continue;
            }
            if at_end(s.vertex) {
                if let Some(at) = self.state_at_split(&d) {
                    self.best_at_dest = self.best_at_dest.min(at.dur);
                }
            }
            for &edge in self.net.out_edges(s.vertex as usize) {
                let Some(next) = self.traverse_with(&s, id, edge as usize, self.req.lts) else {
                    continue;
                };
                if next.dur >= limit || next.dur > self.best_at_dest {
                    continue;
                }
                let at = &mut labels.entry(next.vertex).or_insert([NONE; 2])[self.via_link(&next)];
                let improves = *at == NONE || next.dur < self.states[*at as usize].dur;
                if at_end(next.vertex) {
                    if !self.admit(&next) {
                        continue;
                    }
                } else if !improves {
                    continue;
                }
                let next_id = self.push_state(next);
                if improves {
                    *at = next_id;
                    self.offer(next_id);
                }
            }
        }
    }
}
