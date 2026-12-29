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

impl<D: Labels<Value = i32>> TransferBuilder<D> {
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

    /// The lower pass counts each distinct stop vertex, including
    /// station-only vertices and any cycle back to the origin. They
    /// can affect the final tie order even if omitted from the row.
    pub(in crate::transit) fn priced(
        &mut self,
        net: &StreetNetwork,
        patterns: &[Vec<u32>],
        source: usize,
        vertex: u32,
        rate: crate::transit::station::Rate,
        stop_bound: Option<usize>,
    ) -> Vec<(u32, i32)> {
        // With no complete lower row, exhaust the physical radius.
        let mut stops = stop_bound.unwrap_or(usize::MAX);
        if stops == 0 {
            return Vec::new();
        }
        let pos = &self.pos_of_vertex;
        let hits = &mut self.hits;
        hits.clear();
        self.scratch.visit_station_costs::<false, false>(
            net,
            &[(vertex, 0)],
            TRANSFER_LIMIT_MM,
            i32::MAX - 1,
            rate,
            |v, cost| {
                if let Some(slot) = pos.at(v) {
                    hits.push((slot, cost));
                    stops -= 1;
                }
                stops == 0
            },
        );
        self.select(source, patterns)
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
    ) -> (Vec<(u32, i32)>, usize) {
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
        let mut stops = 0;
        let row = self
            .scratch
            .reached()
            .filter_map(|(v, mm)| {
                let stop = self.order_stop[self.pos_of_vertex.at(v)? as usize];
                stops += 1;
                // Exact row selection only emits the closest stop on
                // some pattern. A station-only vertex can still be on
                // the walk, but can never be its boarding destination.
                (stop as usize != start && !patterns[stop as usize].is_empty())
                    .then_some((stop, mm))
            })
            .collect();
        (row, stops)
    }

    fn reduce(&mut self, s: usize, patterns_for_stop: &[Vec<u32>]) -> Vec<(u32, i32)> {
        let Self {
            scratch,
            hits,
            pos_of_vertex,
            ..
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
        self.select(s, patterns_for_stop)
    }

    fn select(&mut self, s: usize, patterns_for_stop: &[Vec<u32>]) -> Vec<(u32, i32)> {
        let Self {
            order_stop,
            dist,
            best_on_pattern,
            touched_patterns,
            keep,
            hits,
            order,
            ..
        } = self;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::street::{
        build::build_adjacency,
        parkride::{add_vertex_fixed, station_pair},
    };
    use crate::transit::station::Rate;

    #[test]
    fn stop_only_after_every_linked_vertex_has_a_price() {
        let mut street = StreetNetwork::default();
        for x in 0..96 {
            add_vertex_fixed(&mut street, 0, x);
        }
        // Two stops tie on a line. A station-only vertex, a duplicate
        // attachment and a cycle back to the source affect hash order.
        for x in 0..95 {
            let k = street.pair_from.len() as u32;
            station_pair(&mut street, x, x + 1, 1_000, 1, true, (k, false));
        }
        let k = street.pair_from.len() as u32;
        station_pair(&mut street, 0, 3, 2_000, 1, false, (k, false));
        build_adjacency(&mut street);
        let vertices = [0, 1, 2, 3, 1, 4, -1];
        let patterns = vec![
            vec![0],
            vec![0],
            vec![],
            vec![0, 1],
            vec![0],
            vec![2],
            vec![2],
        ];
        let mut builder = TransferBuilder::<super::super::Pages>::new(&street, &vertices, 3);
        for source in [0, 5, 3, 0] {
            let vertex = vertices[source] as u32;
            let rate = Rate::per_step(1222);
            let all = builder
                .row(&street, &patterns, source, vertex, rate, true)
                .0;
            assert_eq!(builder.scratch.touched.len(), street.n_vertices());
            assert!(!all.is_empty());
            let (_, count) = builder.lower_bounds(&street, source, vertex, &patterns);
            assert_eq!(count, 5);
            let bounded = builder.priced(&street, &patterns, source, vertex, rate, Some(count));
            assert_eq!(bounded, all);
            assert!(builder.scratch.touched.len() < street.n_vertices());
            // If some lower hits are too far away at their real length,
            // or if the lower cache was full, collect the whole tree.
            for limit in [Some(count + 1), None] {
                assert_eq!(
                    builder.priced(&street, &patterns, source, vertex, rate, limit),
                    all
                );
                assert_eq!(builder.scratch.touched.len(), street.n_vertices());
            }
        }
    }
}
