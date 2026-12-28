// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Produce one complete transfer row in the same canonical order
//! during graph construction and on a walking speed change.
use super::{Labels, StreetNetwork, WalkSearch, TRANSFER_LIMIT_MM};
use crate::{jcompat::TroveIntKeys, street::stops::StopIndex};

pub(in crate::transit) struct TransferBuilder<D = Vec<[i32; 2]>> {
    pos_of_vertex: StopIndex,
    order_stop: Vec<u32>,
    scratch: WalkSearch<D>,
    dist: Vec<i32>,
    best_on_pattern: Vec<u32>,
    touched_patterns: Vec<u32>,
    keep: Vec<bool>,
    hits: Vec<(u32, i32)>,
    order: Vec<u32>,
}

impl<D: Labels> TransferBuilder<D> {
    pub(in crate::transit) fn new(
        net: &StreetNetwork,
        vertices: &[i32],
        n_patterns: usize,
    ) -> Self {
        let n = vertices.len();
        // stopForStreetVertex: TIntIntHashMap(nStops, 0.5), keys = stop vertices
        // inserted in stop order (unlinked stops put key -1, skipped later).
        let mut by_vertex = TroveIntKeys::with_capacity(n, 0.5);
        for &v in vertices.iter() {
            by_vertex.insert(v);
        }
        let vertex_order: Vec<i32> = by_vertex.iteration_order().filter(|&v| v != -1).collect();
        // Position of each stop vertex in that order, and the stop it maps to.
        let pos_of_vertex = StopIndex::new(&vertex_order, |_| true);
        let order_stop: Vec<u32> = {
            let stops = StopIndex::new(vertices, |_| true);
            vertex_order
                .iter()
                .map(|&v| stops.at(v as u32).expect("vertex from stop list"))
                .collect()
        };

        Self {
            pos_of_vertex,
            order_stop,
            scratch: WalkSearch::new(net),
            dist: vec![i32::MAX; n],
            best_on_pattern: vec![u32::MAX; n_patterns],
            touched_patterns: Vec::new(),
            keep: vec![false; n],
            hits: Vec::new(),
            order: Vec::new(),
        }
    }

    /// The initial distance pass can be skipped only when a previous
    /// search established that a station edge is reachable.
    pub(in crate::transit) fn row(
        &mut self,
        net: &StreetNetwork,
        patterns_for_stop: &[Vec<u32>],
        stop: usize,
        vertex: u32,
        rate: crate::transit::station::Rate,
        known_station: bool,
    ) -> (Vec<(u32, i32)>, bool) {
        let seeds = [(vertex, 0)];
        let timed = if known_station {
            self.scratch
                .station_costs::<false>(net, &seeds, TRANSFER_LIMIT_MM, i32::MAX - 1, rate);
            true
        } else {
            self.scratch
                .walk_cost::<false>(net, &seeds, TRANSFER_LIMIT_MM, i32::MAX - 1, rate.mms)
        };
        (self.reduce(stop, patterns_for_stop), timed)
    }

    /// Search once across all speeds. Dropping station charges can
    /// only increase reachability. Retain every reached platform here
    /// because the winner on a pattern may depend on the passenger.
    pub(in crate::transit) fn lower_bounds(
        &mut self,
        net: &StreetNetwork,
        start: usize,
        vertex: u32,
        patterns: &[Vec<u32>],
    ) -> Vec<(u32, i32)> {
        self.scratch.reset();
        self.scratch.relax::<false>(
            net,
            std::iter::once((vertex as usize, 0, false)),
            TRANSFER_LIMIT_MM,
            |e| {
                if net.edge_flags[e] & crate::street::flags::PATHWAY != 0 {
                    0
                } else {
                    net.pair_length_mm[e / 2].max(0)
                }
            },
        );
        self.scratch
            .reached()
            .filter_map(|(v, mm)| {
                let stop = self.order_stop[self.pos_of_vertex.at(v)? as usize];
                // Exact row selection only emits the closest stop on
                // some pattern. A station-only vertex can still be on
                // the walk, but can never be its boarding destination.
                (stop as usize != start && !patterns[stop as usize].is_empty())
                    .then_some((stop, mm))
            })
            .collect()
    }

    fn reduce(&mut self, s: usize, patterns_for_stop: &[Vec<u32>]) -> Vec<(u32, i32)> {
        let Self {
            pos_of_vertex,
            order_stop,
            scratch,
            dist,
            best_on_pattern,
            touched_patterns,
            keep,
            hits,
            order,
        } = self;
        // getReachedStops: a TIntIntHashMap filled in stopForStreetVertex
        // order, i.e. the stop vertices of the tree within the limit, sorted
        // by their position in `vertex_order`.
        hits.clear();
        hits.extend(
            scratch
                .reached()
                .filter_map(|(v, d)| pos_of_vertex.at(v).map(|k| (k, d))),
        );
        hits.sort_unstable();
        let mut reached = TroveIntKeys::new();
        for &(k, d) in hits.iter() {
            let stop = order_stop[k as usize];
            reached.insert(stop as i32);
            dist[stop as usize] = d;
        }
        // the source itself is not a transfer
        dist[s] = i32::MAX;
        // retainClosestStopsOnPatterns: first stop seen wins a tie
        order.clear();
        order.extend(
            reached
                .iteration_order()
                .map(|k| k as u32)
                .filter(|&k| dist[k as usize] != i32::MAX),
        );
        for &stop in order.iter() {
            let d = dist[stop as usize];
            for &p in &patterns_for_stop[stop as usize] {
                let cur = &mut best_on_pattern[p as usize];
                if *cur == u32::MAX {
                    touched_patterns.push(p);
                    *cur = stop;
                } else if dist[*cur as usize] > d {
                    *cur = stop;
                }
            }
        }
        for &p in touched_patterns.iter() {
            keep[best_on_pattern[p as usize] as usize] = true;
        }
        let row = order
            .iter()
            .filter(|&&t| keep[t as usize])
            .map(|&t| (t, dist[t as usize]))
            .collect();
        // reset the scratch
        for &p in touched_patterns.iter() {
            keep[best_on_pattern[p as usize] as usize] = false;
            best_on_pattern[p as usize] = u32::MAX;
        }
        touched_patterns.clear();
        for &(k, _) in hits.iter() {
            dist[order_stop[k as usize] as usize] = i32::MAX;
        }

        row
    }
}
