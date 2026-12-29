//! A time-limited pedestrian only needs one state per directed edge.
//! Groups follow the original adjacency order. Each visited junction
//! requires one lookup, regardless of how many legal exits it has.
use super::{EdgeMap, Router, StopIndex, StreetNetwork, LINK, NONE};

#[derive(Default)]
pub(super) struct Timed {
    rows: EdgeMap<Row>,
    best: Vec<u32>,
}

struct Row {
    start: u32,
    // From this millisecond onward no exit can improve. MAX is
    // unknown. A larger clock can disable pruning but never truncate it.
    after_ms: u32,
}

// Reverse adjacency flips the edge of a non-loop. Both directions
// of a self-loop retain their original positions in the sorted row.
fn index(net: &StreetNetwork, reverse: bool, e: u32) -> (u32, usize) {
    let from = net.edge_from(e as usize);
    let to = net.edge_to(e as usize);
    let v = if reverse { to } else { from };
    let out = if reverse && from != to { e ^ 1 } else { e };
    let pos = net
        .out_edges(v)
        .binary_search(&out)
        .expect("edge listed at its start");
    (v as u32, pos)
}

impl Timed {
    fn row(&mut self, net: &StreetNetwork, v: u32) -> (&mut Row, &mut Vec<u32>) {
        let row = self.rows.entry(v).or_insert_with(|| {
            let start = self.best.len();
            self.best
                .resize(start + net.out_edges(v as usize).len(), NONE);
            Row {
                start: start as u32,
                after_ms: u32::MAX,
            }
        });
        (row, &mut self.best)
    }

    pub(super) fn get(&self, net: &StreetNetwork, reverse: bool, e: u32) -> Option<&[u32]> {
        let (v, pos) = index(net, reverse, e);
        let id = &self.best[self.rows.get(&v)?.start as usize + pos];
        (*id != NONE).then(|| std::slice::from_ref(id))
    }
}

impl Router<'_> {
    pub(super) fn walk_timed_edges(&mut self, stops: &StopIndex, cancel: &crate::CancelToken) {
        let net = self.net;
        let mut labels = Timed::default();
        // Both seeds cover partial edges. Only an arrival over the
        // full edge can set a useful turn-adjusted entry time.
        for (i, state) in self.states.iter().enumerate() {
            let (v, pos) = index(net, self.reverse, state.back_edge as u32);
            let start = labels.row(net, v).0.start;
            labels.best[start as usize + pos] = i as u32;
        }
        // Preserve the original seconds queue and its tie order. A
        // replacement can beat a state expanded in the same second.
        // Mark it stale without disturbing its descendants' back pointers.
        let mut stale = Vec::new();
        let mut entered = Vec::new();
        let mut polled = 0usize;
        while let Some((_, id)) = self.queue.poll() {
            polled += 1;
            if polled.is_multiple_of(1024) && cancel.is_cancelled() {
                return;
            }
            if stale.get(id as usize) == Some(&true) {
                continue;
            }
            let current = self.states[id as usize].clone();
            let (row, best) = labels.row(net, current.vertex);
            let now = current.millis();
            if row.after_ms != u32::MAX && i64::from(row.after_ms) <= now {
                continue;
            }
            if let Some(stop) = stops.at(current.vertex) {
                let t = self.stops.entry(stop).or_insert_with(|| {
                    self.stops_order.push(stop);
                    i32::MAX
                });
                *t = (*t).min(current.dur);
            }
            let mut last_entry = now;
            let start = row.start as usize;
            entered.resize(best.len(), u32::MAX);
            for (pos, e) in net.edges(current.vertex as usize, self.reverse).enumerate() {
                let at = start + pos;
                let bound = entered[at];
                if bound != u32::MAX && i64::from(bound) <= now {
                    continue;
                }
                let entry = self.walk_entry_ms(&current, e as usize);
                last_entry = last_entry.max(entry);
                if bound != u32::MAX && i64::from(bound) <= entry {
                    continue;
                }
                let Some(next) =
                    self.traverse_at(&current, id, e as usize, self.req.lts, Some(entry))
                else {
                    continue;
                };
                if next.dur >= self.time_limit {
                    continue;
                }
                let old = best[at];
                if old != NONE {
                    if next.millis() >= self.states[old as usize].millis() {
                        continue;
                    }
                    stale.resize(self.states.len(), false);
                    stale[old as usize] = true;
                }
                let dur = next.dur;
                let new_id = self.push_state(next);
                best[at] = new_id;
                entered[at] = u32::try_from(entry).unwrap_or(u32::MAX);
                self.queue.offer((dur, new_id));
            }
            // All exits now have a witness at or before last_entry,
            // or cannot admit that early a full traversal. An approach
            // by a connector cannot establish this for other connectors.
            if current.back == NONE || net.edge_flags[current.back_edge as usize] & LINK == 0 {
                row.after_ms = row
                    .after_ms
                    .min(u32::try_from(last_entry).unwrap_or(u32::MAX));
            }
        }
        self.timed = Some(labels);
    }
}
