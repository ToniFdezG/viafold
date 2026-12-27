//! Exact last-mile distances, computed from the destination end of the walk.
//!
//! A forward path from a stop to a vertex is a reverse path in the incoming
//! adjacency list, with the same directed edge flags and costs. The only
//! previous-edge constraint in the distance tree forbids consecutive LINKs.
//! That rule is symmetric. Two states per vertex suffice, one for each
//! possible LINK flag. A combined virtual source is safe when the total
//! budget is no larger than the independent vertex cutoff. Larger budgets
//! require two vertex searches so a path beyond 2 km cannot dominate.
//!
//! Keys describe graph endpoints, optional along-edge millimeters and a
//! radius. Neither exact input coordinates nor off-street offsets are
//! needed. The index is in memory only, owned by a single graph.

use super::walk::WalkScratch as Scratch;
use super::walk::{egress_cost, stop_envelope, Envelope, EGRESS_LIMIT_MM};
use super::TransitLayer;
#[cfg(test)]
use crate::street::flags::{ALLOWS_PEDESTRIAN, LINK};
use crate::street::link::Split;
use crate::street::StreetNetwork;
use crate::CancelToken;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

type Entry = (u32, i32);
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
enum Root {
    Vertex(u32),
    Both([(u32, i32); 2]),
}
type Key = (Root, i32, i32);
type Stops = Arc<[Entry]>;
const NONE: u32 = u32::MAX;
const MAX_VERTICES: usize = 8192;
const MAX_PAIRS: usize = 2 * 1024 * 1024;

#[derive(Default, Debug)]
struct Cache {
    entries: HashMap<Key, Stops>,
    fifo: VecDeque<Key>,
    pairs: usize,
}

impl Cache {
    fn insert(&mut self, vertex: Key, stops: Stops, max_vertices: usize, max_pairs: usize) {
        // Another worker may have finished the same vertex in the meantime.
        if self.entries.contains_key(&vertex) || stops.len() > max_pairs || max_vertices == 0 {
            return;
        }
        while self.pairs + stops.len() > max_pairs || self.entries.len() >= max_vertices {
            let oldest = self.fifo.pop_front().expect("nonempty bounded cache");
            self.pairs -= self
                .entries
                .remove(&oldest)
                .expect("one FIFO entry per key")
                .len();
        }
        self.pairs += stops.len();
        self.fifo.push_back(vertex);
        self.entries.insert(vertex, stops);
    }
}

/// Dense vertex lookup with a linked list for stops sharing an attachment.
#[derive(Debug)]
pub(crate) struct LastMile {
    head: Vec<u32>,
    next: Vec<u32>,
    envelopes: Vec<Envelope>,
    speed_sensitive: bool,
    cache: Mutex<Cache>,
}

impl LastMile {
    pub(crate) fn new(net: &StreetNetwork, layer: &TransitLayer) -> Self {
        let n = layer.n_stops();
        let mut head = vec![NONE; net.n_vertices()];
        let mut next = vec![NONE; n];
        let mut envelopes = vec![(0., 0., 0., 0.); n];
        for (s, &v) in layer.stop_vertex.iter().enumerate() {
            if v >= 0 {
                next[s] = std::mem::replace(&mut head[v as usize], s as u32);
                envelopes[s] = stop_envelope(layer, net, s);
            }
        }
        Self {
            head,
            next,
            envelopes,
            speed_sensitive: net.has_station_edges,
            cache: Mutex::default(),
        }
    }

    fn stops(
        &self,
        net: &StreetNetwork,
        root: Root,
        (radius, speed): (i32, i32),
        scratch: &mut Option<Scratch>,
    ) -> Stops {
        if let Some(row) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .get(&(root, radius, speed))
        {
            return Arc::clone(row);
        }
        // Never block a competing search on a cold miss.
        let row = scratch
            .get_or_insert_with(|| Scratch::new(net))
            .reverse(net, self, root, radius, speed);
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(
            (root, radius, speed),
            Arc::clone(&row),
            MAX_VERTICES,
            MAX_PAIRS,
        );
        row
    }

    fn cost_row(
        &self,
        net: &StreetNetwork,
        sp: &Split,
        (lat, lon): (f64, f64),
        (radius, speed): (i32, i32),
        scratch: &mut Option<Scratch>,
    ) -> Vec<Entry> {
        let in_envelope = |s: u32| {
            let (south, north, west, east) = self.envelopes[s as usize];
            south < lat && lat < north && west < lon && lon < east
        };
        // Any accepted cost c satisfies c < speed_mm_s * seconds.
        // For budgets <= 2 km each vertex path is <= c, so the vertex
        // cutoff cannot reject the minimum after adding along-edge costs.
        if radius <= EGRESS_LIMIT_MM {
            let root = Root::Both([(sp.vertex0, sp.distance0_mm), (sp.vertex1, sp.distance1_mm)]);
            let stops = self.stops(net, root, (radius, speed), scratch);
            return stops
                .iter()
                .filter_map(|&(s, d)| {
                    if !in_envelope(s) {
                        return None;
                    }
                    Some((s, d.checked_add(sp.distance_to_edge_mm)?))
                })
                .collect();
        }
        let a = self.stops(
            net,
            Root::Vertex(sp.vertex0),
            (i32::MAX - 1, speed),
            scratch,
        );
        let b = self.stops(
            net,
            Root::Vertex(sp.vertex1),
            (i32::MAX - 1, speed),
            scratch,
        );
        let mut out = Vec::with_capacity(a.len().max(b.len()));
        // Merge in stop order, including stops reachable from just one end.
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            let s = a
                .get(i)
                .map_or(NONE, |e| e.0)
                .min(b.get(j).map_or(NONE, |e| e.0));
            let take = |values: &[Entry], k: &mut usize| {
                if let Some(&(id, d)) = values.get(*k) {
                    if id == s {
                        *k += 1;
                        return d;
                    }
                }
                i32::MAX
            };
            let (d0, d1) = (take(&a, &mut i), take(&b, &mut j));
            if in_envelope(s) {
                if let Some(d) = egress_cost(d0, d1, sp) {
                    out.push((s, d));
                }
            }
        }
        out
    }

    pub(crate) fn tables(
        &self,
        net: &StreetNetwork,
        points: &[(f64, f64)],
        splits: &[Option<Split>],
        threads: usize,
        (walk_limit_mm, speed): (i32, i32),
        cancel: &CancelToken,
    ) -> Option<Vec<Vec<Entry>>> {
        // The final point-to-edge and along-edge distances are nonnegative.
        // No path beyond the request budget can pass the seconds filter.
        // Round the search radius UP to 250 m for reuse across nearby speeds.
        // The original second-level filter still runs after the exact merge.
        let speed = if self.speed_sensitive { speed } else { 1000 };
        let radius = if walk_limit_mm <= EGRESS_LIMIT_MM {
            (walk_limit_mm.max(0) as u32).next_multiple_of(250_000) as i32
        } else {
            // Keep this distinction even for a budget of 2 km plus one mm.
            walk_limit_mm
        };
        let mut out = vec![Vec::new(); points.len()];
        const BATCH: usize = 32;
        let n = crate::street::router::worker_threads(threads, out.len().div_ceil(BATCH));
        let jobs = Mutex::new(out.chunks_mut(BATCH).enumerate());
        crate::sys::scoped(0..n, |_| {
            let mut scratch = None;
            loop {
                let Some((batch, chunk)) = jobs.lock().unwrap_or_else(|e| e.into_inner()).next()
                else {
                    break;
                };
                for (offset, slot) in chunk.iter_mut().enumerate() {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let i = batch * BATCH + offset;
                    if let Some(sp) = splits[i].as_ref() {
                        *slot = self.cost_row(net, sp, points[i], (radius, speed), &mut scratch);
                    }
                }
            }
        });
        (!cancel.is_cancelled()).then_some(out)
    }
}

impl Scratch {
    fn reverse(
        &mut self,
        net: &StreetNetwork,
        index: &LastMile,
        root: Root,
        radius: i32,
        speed: i32,
    ) -> Stops {
        match root {
            Root::Vertex(v) => {
                self.walk_cost::<true>(net, &[(v, 0)], EGRESS_LIMIT_MM, radius, speed)
            }
            Root::Both(ref ends) => {
                self.walk_cost::<true>(net, ends, EGRESS_LIMIT_MM, radius, speed)
            }
        };
        let mut out = Vec::new();
        for (v, d) in self.reached() {
            let mut s = index.head[v as usize];
            while s != NONE {
                out.push((s, d));
                s = index.next[s as usize];
            }
        }
        out.sort_unstable();
        out.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transpose_matches_forward_edge_relaxation_at_every_vertex() {
        use crate::transit::walk::{walk_distance_tree_with, TreeScratch};
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "transfer.zip",
                include_bytes!("../../../../tests/fixtures/fixture.zip"),
            )],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let mut street = graph.street().clone();
        let layer = graph.transit().unwrap();
        for directed in [false, true] {
            if directed {
                // Add one-way walks, consecutive LINKs and tiny costs. This
                // deliberately defeats any shortcut based on geometric range.
                for (e, flags) in street.edge_flags.iter_mut().enumerate() {
                    if e % 11 == 1 {
                        *flags &= !ALLOWS_PEDESTRIAN;
                    }
                    if e % 5 == 1 {
                        *flags |= LINK;
                    }
                }
                for v in street.pair_length_mm.iter_mut().step_by(13) {
                    *v = 0;
                }
            }
            let index = LastMile::new(&street, layer);
            let mut rows = vec![Vec::<Entry>::new(); street.n_vertices()];
            let mut forward = TreeScratch::new(&street);
            let mut compact = Scratch::new(&street);
            for (s, &v) in layer.stop_vertex.iter().enumerate() {
                if v < 0 {
                    continue;
                }
                let tree =
                    walk_distance_tree_with(&street, v as usize, EGRESS_LIMIT_MM, &mut forward);
                compact.search::<false>(&street, v as u32, EGRESS_LIMIT_MM);
                let mut measured = compact.reached().collect::<Vec<_>>();
                measured.sort_unstable();
                assert_eq!(measured, tree);
                for (vertex, d) in tree {
                    rows[vertex as usize].push((s as u32, d));
                }
            }
            let mut reverse = Scratch::new(&street);
            for (v, want) in rows.iter().enumerate() {
                assert_eq!(
                    reverse
                        .reverse(
                            &street,
                            &index,
                            Root::Vertex(v as u32),
                            EGRESS_LIMIT_MM,
                            1000
                        )
                        .as_ref(),
                    want,
                    "vertex {v}"
                );
            }

            // Compare the weighted virtual source to the independent per-edge
            // oracle above. Include roots at, inside and outside the radius.
            let mut observed = 0;
            for k in (0..street.pair_length_mm.len()).step_by(7) {
                let v0 = street.pair_from[k];
                let v1 = street.pair_to[k];
                let length = street.pair_length_mm[k];
                for offset in [0, length / 3, length] {
                    let sp = Split {
                        edge: (2 * k) as u32,
                        vertex0: v0,
                        vertex1: v1,
                        distance0_mm: offset,
                        distance1_mm: length - offset,
                        distance_to_edge_mm: 19,
                        seg: 0,
                        fixed_lat: 0,
                        fixed_lon: 0,
                    };
                    let at = |v: u32, stop: u32| {
                        rows[v as usize]
                            .iter()
                            .find(|e| e.0 == stop)
                            .map_or(i32::MAX, |e| e.1)
                    };
                    let point = (38.905, -77.04);
                    let expected: Vec<_> = (0..layer.n_stops() as u32)
                        .filter_map(|s| {
                            let (south, north, west, east) = index.envelopes[s as usize];
                            if !(south < point.0
                                && point.0 < north
                                && west < point.1
                                && point.1 < east)
                            {
                                return None;
                            }
                            Some((s, egress_cost(at(v0, s), at(v1, s), &sp)?))
                        })
                        .collect();
                    let mut scratch = None;
                    for radius in [
                        1,
                        250_000,
                        1_250_000,
                        EGRESS_LIMIT_MM,
                        EGRESS_LIMIT_MM + 1,
                        4_000_000,
                    ] {
                        let expect: Vec<_> =
                            expected.iter().copied().filter(|e| e.1 < radius).collect();
                        observed += expect.len();
                        let result: Vec<_> = index
                            .cost_row(&street, &sp, point, (radius, 1000), &mut scratch)
                            .into_iter()
                            .filter(|e| e.1 < radius)
                            .collect();
                        assert_eq!(result, expect, "edge {k}, offset {offset}, radius {radius}");
                    }
                }
            }
            assert!(observed > 0);
        }
    }

    #[test]
    fn bounded_fifo_counts_empty_rows_and_does_not_duplicate_keys() {
        let mut c = Cache::default();
        for k in [0, 0, 1, 2] {
            c.insert((Root::Vertex(k), 100, 1000), Arc::new([]), 2, 3);
        }
        assert_eq!(
            c.fifo,
            [(Root::Vertex(1), 100, 1000), (Root::Vertex(2), 100, 1000)]
        );
        c.insert(
            (Root::Vertex(3), 100, 1000),
            Arc::new([(1, 10), (2, 20)]),
            2,
            3,
        );
        c.insert((Root::Vertex(3), 100, 1000), Arc::new([(2, 10)]), 2, 3);
        assert_eq!(c.pairs, 2);
        c.insert(
            (Root::Vertex(4), 100, 1000),
            Arc::new([(3, 20), (4, 30)]),
            2,
            3,
        );
        assert_eq!(c.fifo, [(Root::Vertex(4), 100, 1000)]);
        c.insert((Root::Vertex(5), 100, 1000), Arc::new([(0, 2); 4]), 2, 3);
        assert_eq!(c.fifo, [(Root::Vertex(4), 100, 1000)]);
    }
}
