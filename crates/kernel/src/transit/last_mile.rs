//! Exact last-mile distances, computed from the destination end of the walk.
//!
//! A forward path from a stop to a vertex is a reverse path in the incoming
//! adjacency list, with the same directed edge flags and costs. The only
//! previous-edge constraint in the distance tree forbids consecutive LINKs.
//! That rule is symmetric. Two states per vertex suffice, one for each
//! possible LINK flag. Keep the two endpoints of a split separate until
//! after applying the inclusive 2 km cutoff to each path.
//!
//! An entry contains only stop IDs and lengths in millimeters for an actual
//! graph vertex. It is independent of request times, speeds and coordinates.
//! No addresses, routes or queries are cached. Every network owns its index.

use super::walk::{egress_cost, stop_envelope, Envelope, EGRESS_LIMIT_MM};
use super::TransitLayer;
use crate::street::flags::{ALLOWS_PEDESTRIAN, LINK};
use crate::street::link::Split;
use crate::street::router::RadixHeap;
use crate::street::StreetNetwork;
use crate::CancelToken;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

type Entry = (u32, i32);
type Key = (u32, i32);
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
            cache: Mutex::default(),
        }
    }

    fn stops(
        &self,
        net: &StreetNetwork,
        v: u32,
        radius: i32,
        scratch: &mut Option<Scratch>,
    ) -> Stops {
        if let Some(row) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .get(&(v, radius))
        {
            return Arc::clone(row);
        }
        // Never block a competing search on a cold miss.
        let row = scratch
            .get_or_insert_with(|| Scratch::new(net))
            .reverse(net, self, v, radius);
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(
            (v, radius),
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
        radius: i32,
        scratch: &mut Option<Scratch>,
    ) -> Vec<Entry> {
        let a = self.stops(net, sp.vertex0, radius, scratch);
        let b = self.stops(net, sp.vertex1, radius, scratch);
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
            let (south, north, west, east) = self.envelopes[s as usize];
            if south < lat && lat < north && west < lon && lon < east {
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
        walk_limit_mm: i32,
        cancel: &CancelToken,
    ) -> Option<Vec<Vec<Entry>>> {
        // The final point-to-edge and along-edge distances are nonnegative.
        // No path beyond the request budget can pass the seconds filter.
        // Round the search radius UP to 250 m for reuse across nearby speeds.
        // The original second-level filter still runs after the exact merge.
        let radius =
            (walk_limit_mm.clamp(0, EGRESS_LIMIT_MM) as u32).next_multiple_of(250_000) as i32;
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
                        *slot = self.cost_row(net, sp, points[i], radius, &mut scratch);
                    }
                }
            }
        });
        (!cancel.is_cancelled()).then_some(out)
    }
}

/// Working storage is allocated on a cache miss, reused for the worker's
/// remaining vertices and dropped before the RAPTOR phase.
struct Scratch {
    best: Vec<[i32; 2]>,
    touched: Vec<u32>,
    heap: RadixHeap,
}

impl Scratch {
    fn new(net: &StreetNetwork) -> Self {
        Self {
            best: vec![[i32::MAX; 2]; net.n_vertices()],
            touched: Vec::new(),
            heap: RadixHeap::default(),
        }
    }

    fn reverse(
        &mut self,
        net: &StreetNetwork,
        index: &LastMile,
        vertex: u32,
        radius: i32,
    ) -> Stops {
        // The reference collects distances from traversed edges. Do not
        // seed the root as its own zero-distance stop. A cycle can reach it.
        let mut state = Some((vertex as usize, 0_i32, false));
        while let Some((v, d, link)) = state.take() {
            for &edge in net.in_edges(v) {
                let e = edge as usize;
                let flags = net.edge_flags[e];
                let is_link = flags & LINK != 0;
                if flags & ALLOWS_PEDESTRIAN == 0 || (link && is_link) {
                    continue;
                }
                let dist = d.saturating_add(net.pair_length_mm[e / 2].max(1));
                if dist > radius {
                    continue;
                }
                let u = net.edge_from(e);
                let best = &mut self.best[u];
                if dist >= best[is_link as usize] || dist >= best[0] {
                    continue;
                }
                if *best == [i32::MAX; 2] {
                    self.touched.push(u as u32);
                }
                best[is_link as usize] = dist;
                self.heap.push(dist, edge);
            }
            while let Some((dist, edge)) = self.heap.pop() {
                let e = edge as usize;
                let u = net.edge_from(e);
                let is_link = net.edge_flags[e] & LINK != 0;
                let best = self.best[u];
                if dist == best[is_link as usize] && (!is_link || dist < best[0]) {
                    state = Some((u, dist, is_link));
                    break;
                }
            }
        }
        self.heap.clear();
        let mut out = Vec::new();
        for v in self.touched.drain(..) {
            let mut s = index.head[v as usize];
            let [a, b] = std::mem::replace(&mut self.best[v as usize], [i32::MAX; 2]);
            while s != NONE {
                out.push((s, a.min(b)));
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
            for (s, &v) in layer.stop_vertex.iter().enumerate() {
                if v < 0 {
                    continue;
                }
                let tree =
                    walk_distance_tree_with(&street, v as usize, EGRESS_LIMIT_MM, &mut forward);
                for (vertex, d) in tree {
                    rows[vertex as usize].push((s as u32, d));
                }
            }
            let mut reverse = Scratch::new(&street);
            for (v, want) in rows.iter().enumerate() {
                assert_eq!(
                    reverse
                        .reverse(&street, &index, v as u32, EGRESS_LIMIT_MM)
                        .as_ref(),
                    want,
                    "vertex {v}"
                );
            }
        }
    }

    #[test]
    fn bounded_fifo_counts_empty_rows_and_does_not_duplicate_keys() {
        let mut c = Cache::default();
        for k in [0, 0, 1, 2] {
            c.insert((k, 100), Arc::new([]), 2, 3);
        }
        assert_eq!(c.fifo, [(1, 100), (2, 100)]);
        c.insert((3, 100), Arc::new([(1, 10), (2, 20)]), 2, 3);
        c.insert((3, 100), Arc::new([(2, 10)]), 2, 3);
        assert_eq!(c.pairs, 2);
        c.insert((4, 100), Arc::new([(3, 20), (4, 30)]), 2, 3);
        assert_eq!(c.fifo, [(4, 100)]);
        c.insert((5, 100), Arc::new([(0, 2); 4]), 2, 3);
        assert_eq!(c.fifo, [(4, 100)]);
    }
}
