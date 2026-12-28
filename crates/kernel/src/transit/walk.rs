// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Walking transfer radii and destination linkage. Only the stop-to-stop
//! transfers survive graph compilation. See last_mile.rs for point egress.

use super::TransitLayer;
use crate::jcompat::TroveIntKeys;
use crate::street::flags::{ALLOWS_PEDESTRIAN, LINK};
use crate::street::geom::FIXED_FACTOR;
use crate::street::link::Split;
use crate::street::router::{split_starts, walk_edge_seconds, walk_to_point, RadixHeap};
use crate::street::StreetNetwork;

/// Transfer search limit (R5 `TRANSFER_DISTANCE_LIMIT_METERS`), inclusive.
pub const TRANSFER_LIMIT_MM: i32 = 1_000_000;
/// Egress tree limit (R5 `WALK_DISTANCE_LIMIT_METERS`), inclusive.
pub const EGRESS_LIMIT_MM: i32 = 2_000_000;
const EGRESS_LIMIT_M: f64 = 2000.0;
/// R5 `SphericalDistanceLibrary.EARTH_CIRCUMFERENCE_METERS`.
const EARTH_CIRCUMFERENCE_M: f64 = 40_041.438_5 * 1000.0;

/// Two distances per vertex, one per incoming LINK status. A shorter
/// arrival over a non-link allows every continuation that a link allows.
/// Keep the other label only if strictly faster. Forward trees serve
/// transfers and grids, incoming trees serve point destinations.
pub(super) struct WalkScratch {
    best: Vec<[i32; 2]>,
    touched: Vec<u32>,
    heap: RadixHeap,
    station: Option<Box<StationQueue>>,
}

/// Additional scratch only for walks reaching station facilities.
#[derive(Default)]
struct StationQueue {
    heap: RadixHeap<(u32, i32)>,
    costs: Vec<i32>,
}

impl WalkScratch {
    pub(super) fn new(net: &StreetNetwork) -> Self {
        Self {
            best: vec![[i32::MAX; 2]; net.n_vertices()],
            touched: Vec::new(),
            heap: RadixHeap::default(),
            station: None,
        }
    }

    #[cfg(test)]
    pub(super) fn search<const REVERSE: bool>(
        &mut self,
        net: &StreetNetwork,
        vertex: u32,
        radius: i32,
    ) {
        self.walk_cost::<REVERSE>(net, &[(vertex, 0)], radius, radius, 1000);
    }

    /// Relax all virtual roots before popping a bucket. This is equivalent
    /// to a virtual source with one nonnegative incoming cost per endpoint.
    /// Each first expansion starts off-link. A root itself is not a result.
    pub(super) fn walk_cost<const REVERSE: bool>(
        &mut self,
        net: &StreetNetwork,
        seeds: &[(u32, i32)],
        physical_mm: i32,
        max_cost: i32,
        speed_mms: i32,
    ) -> bool {
        self.reset();
        let radius = physical_mm.min(max_cost);
        // The reference collects distances from traversed edges. Do not
        // seed the root as its own zero-distance stop. A cycle can reach it.
        let pending = seeds
            .iter()
            .copied()
            .filter(|&(_, d)| d < radius)
            .map(|(vertex, d)| (vertex as usize, d, false));
        let mut timed = false;
        self.relax::<REVERSE>(net, pending, radius, |e| {
            timed |= net.edge_flags[e] & crate::street::flags::PATHWAY != 0;
            net.pair_length_mm[e / 2]
        });
        // The first timed edge must be reachable through a plain prefix.
        // Leave the common case on the allocation-free distance search.
        if timed {
            self.station_costs::<REVERSE>(net, seeds, physical_mm, max_cost, speed_mms);
        }
        timed
    }

    /// Distinct labels for time and physical distance when a station charges
    /// fixed or individually rounded seconds. At heap pop all previous labels have no greater cost.
    /// Only a strictly shorter distance can still improve a continuation.
    /// Keep charges as integer speed-scaled seconds until final reduction.
    fn station_costs<const REVERSE: bool>(
        &mut self,
        net: &StreetNetwork,
        seeds: &[(u32, i32)],
        physical_mm: i32,
        max_cost: i32,
        speed_mms: i32,
    ) {
        self.reset();
        let queue = self.station.get_or_insert_with(Default::default);
        // The seeds are virtual, and must all be expanded before popping
        // the first key. They can have different, unordered initial costs.
        let mut starts = seeds.iter().copied().filter(|&(_, c)| c <= max_cost);
        loop {
            let (cost, d, v, link) = if let Some((v, cost)) = starts.next() {
                (cost, 0_i32, v as usize, false)
            } else if let Some((cost, (edge, d))) = queue.heap.pop() {
                let e = edge as usize;
                let v = if REVERSE {
                    net.edge_from(e)
                } else {
                    net.edge_to(e)
                };
                let link = net.edge_flags[e] & LINK != 0;
                // The queue is ordered by cost. Reuse the two distance
                // slots as minimum settled lengths. A shorter equal-cost
                // arrival can still improve a continuation.
                let lengths = &mut self.best[v];
                if lengths[usize::from(link)] <= d {
                    continue;
                }
                if *lengths == [i32::MAX; 2] {
                    self.touched.push(v as u32);
                    queue.costs.push(cost);
                }
                lengths[usize::from(link)] = d;
                (cost, d, v, link)
            } else {
                break;
            };
            for edge in net.edges(v, REVERSE) {
                let e = edge as usize;
                let flags = net.edge_flags[e];
                let next_link = flags & LINK != 0;
                if flags & ALLOWS_PEDESTRIAN == 0 || (link && next_link) {
                    continue;
                }
                let u = if REVERSE {
                    net.edge_from(e)
                } else {
                    net.edge_to(e)
                };
                let mm = net.pair_length_mm[e / 2];
                let len = d.saturating_add(mm.max(0));
                if len > physical_mm || self.best[u][usize::from(next_link)] <= len {
                    continue;
                }
                let seconds = crate::street::flags::station_seconds(flags, mm, speed_mms);
                let expense = if seconds > 0 {
                    seconds.saturating_mul(speed_mms)
                } else {
                    mm.max(1)
                };
                let time = cost.saturating_add(expense);
                if time <= max_cost && time < i32::MAX {
                    queue.heap.push(time, (edge, len));
                }
            }
        }
        queue.heap.clear();
        // After the search callers only need the cheapest arrival over
        // both link states. The first settled cost is that minimum.
        for (&v, cost) in self.touched.iter().zip(queue.costs.drain(..)) {
            self.best[v as usize] = [cost, i32::MAX];
        }
    }

    /// Access uses seconds, directional slope costs and an exclusive time
    /// horizon. The two origin states are real edge arrivals, including
    /// their LINK bit. They remain valid even outside the search horizon.
    pub(super) fn access(
        &mut self,
        net: &StreetNetwork,
        origin: &Split,
        destinations: &[Option<Split>],
        speed: f32,
        limit: i32,
        direct: &mut Vec<i32>,
    ) {
        self.reset();
        let mms = (speed * 1000.0f32) as i32;
        let starts = split_starts(origin, mms, |_| speed).map(|(e, t)| {
            let u = net.edge_to(e);
            let link = net.edge_flags[e] & LINK != 0;
            let best = &mut self.best[u];
            if *best == [i32::MAX; 2] {
                self.touched.push(u as u32);
            }
            best[link as usize] = best[link as usize].min(t);
            (u, t, link)
        });
        self.relax::<false>(net, starts.into_iter(), limit - 1, |e| {
            walk_edge_seconds(net, e, speed)
        });
        direct.clear();
        direct.extend(destinations.iter().map(|d| {
            d.as_ref()
                .and_then(|dest| walk_to_point(origin, dest, mms, |v| self.distance(v)))
                .map_or(i32::MAX, |t| t.min(i64::from(i32::MAX - 1)) as i32)
        }));
    }

    fn reset(&mut self) {
        for v in self.touched.drain(..) {
            self.best[v as usize] = [i32::MAX; 2];
        }
    }

    fn relax<const REVERSE: bool>(
        &mut self,
        net: &StreetNetwork,
        mut pending: impl Iterator<Item = (usize, i32, bool)>,
        radius: i32,
        mut cost: impl FnMut(usize) -> i32,
    ) {
        let mut state = pending.next();
        while let Some((v, d, link)) = state.take() {
            for edge in net.edges(v, REVERSE) {
                let e = edge as usize;
                let flags = net.edge_flags[e];
                let is_link = flags & LINK != 0;
                if flags & ALLOWS_PEDESTRIAN == 0 || (link && is_link) {
                    continue;
                }
                let dist = d.saturating_add(cost(e).max(1));
                if dist > radius {
                    continue;
                }
                let u = if REVERSE {
                    net.edge_from(e)
                } else {
                    net.edge_to(e)
                };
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
            if let Some(seed) = pending.next() {
                state = Some(seed);
                continue;
            }
            while let Some((dist, edge)) = self.heap.pop() {
                let e = edge as usize;
                let u = if REVERSE {
                    net.edge_from(e)
                } else {
                    net.edge_to(e)
                };
                let is_link = net.edge_flags[e] & LINK != 0;
                let best = self.best[u];
                if dist == best[is_link as usize] && (!is_link || dist < best[0]) {
                    state = Some((u, dist, is_link));
                    break;
                }
            }
        }
        self.heap.clear();
    }
    pub(super) fn distance(&self, vertex: u32) -> i32 {
        let [a, b] = self.best[vertex as usize];
        a.min(b)
    }
    pub(super) fn reached(&self) -> impl Iterator<Item = (u32, i32)> + '_ {
        self.touched.iter().map(|&v| (v, self.distance(v)))
    }
}

/// Per-edge storage for cycling and for the independent walking oracle.
pub(crate) struct TreeScratch {
    best_edge: Vec<i32>,
    touched_edges: Vec<u32>,
    best_vertex: Vec<i32>,
    heap: RadixHeap,
}

impl TreeScratch {
    pub(crate) fn new(net: &StreetNetwork) -> Self {
        TreeScratch {
            best_edge: vec![i32::MAX; net.n_edges()],
            touched_edges: Vec::new(),
            best_vertex: vec![i32::MAX; net.n_vertices()],
            heap: RadixHeap::default(),
        }
    }
}

#[cfg(test)]
/// A reference walking distance tree with reused buffers. The distances are shortest
/// path lengths, so they do not depend on the order in which equal
/// distances leave the queue.
pub(crate) fn walk_distance_tree_with(
    net: &StreetNetwork,
    origin: usize,
    limit_mm: i32,
    sc: &mut TreeScratch,
) -> Vec<(u32, i32)> {
    let TreeScratch {
        best_edge,
        touched_edges,
        best_vertex,
        heap,
    } = sc;
    heap.clear();
    // Relax the edges out of `v`, reached by `from_edge` (none at the
    // origin) at distance `d`.
    let mut next = Some((None::<usize>, 0i32, origin));
    while let Some((from_edge, d, v)) = next.take() {
        for &f in net.out_edges(v) {
            let flags = net.edge_flags[f as usize];
            if flags & ALLOWS_PEDESTRIAN == 0 {
                continue;
            }
            if let Some(e) = from_edge {
                if flags & LINK != 0 && net.edge_flags[e] & LINK != 0 {
                    continue;
                }
            }
            let mut d1 = d.saturating_add(net.pair_length_mm[f as usize / 2]);
            if d1 == d {
                d1 += 1;
            }
            if d1 > limit_mm {
                continue;
            }
            let cur = &mut best_edge[f as usize];
            if d1 < *cur {
                if *cur == i32::MAX {
                    touched_edges.push(f);
                }
                *cur = d1;
                heap.push(d1, f);
            }
        }
        while let Some((d, e)) = heap.pop() {
            if d > best_edge[e as usize] {
                continue;
            }
            next = Some((Some(e as usize), d, net.edge_to(e as usize)));
            break;
        }
    }
    let mut out = Vec::new();
    for &e in touched_edges.iter() {
        let v = net.edge_to(e as usize);
        let d = std::mem::replace(&mut best_edge[e as usize], i32::MAX);
        if best_vertex[v] == i32::MAX {
            out.push((v as u32, 0));
        }
        best_vertex[v] = best_vertex[v].min(d);
    }
    touched_edges.clear();
    for (v, d) in out.iter_mut() {
        *d = std::mem::replace(&mut best_vertex[*v as usize], i32::MAX);
    }
    out.sort_unstable();
    out
}

/// Shortest distance (mm) from an origin split to every vertex within
/// `limit_mm`, as the distance-minimising bicycle `StreetRouter` of R5's
/// bicycle `EgressCostTable` (a request with R5's defaults, so at the
/// highest level of traffic stress): edges that allow cycling or walking
/// (the bicycle is walked where it may not be ridden), zero-length edges
/// count 1 mm, two LINK edges in a row are not allowed. The two start
/// states sit at the ends of the split edge (the distance along it plus
/// the distance to it) and are kept whatever their distance. Returns
/// `(vertex, mm)` sorted by vertex.
pub(crate) fn bike_distance_tree(
    net: &StreetNetwork,
    origin: &Split,
    limit_mm: i32,
    sc: &mut TreeScratch,
) -> Vec<(u32, i32)> {
    use crate::street::flags::ALLOWS_BIKE;
    let TreeScratch {
        best_edge,
        touched_edges,
        best_vertex,
        heap,
    } = sc;
    heap.clear();
    let fwd = origin.edge as usize;
    for (e, d) in [
        (fwd + 1, origin.distance0_mm + origin.distance_to_edge_mm),
        (fwd, origin.distance1_mm + origin.distance_to_edge_mm),
    ] {
        if d < best_edge[e] {
            if best_edge[e] == i32::MAX {
                touched_edges.push(e as u32);
            }
            best_edge[e] = d;
            heap.push(d, e as u32);
        }
    }
    while let Some((d, e)) = heap.pop() {
        let e = e as usize;
        if d > best_edge[e] {
            continue;
        }
        let e_link = net.edge_flags[e] & LINK != 0;
        for &f in net.out_edges(net.edge_to(e)) {
            let flags = net.edge_flags[f as usize];
            if flags & (ALLOWS_BIKE | ALLOWS_PEDESTRIAN) == 0 || (e_link && flags & LINK != 0) {
                continue;
            }
            let mut d1 = d.saturating_add(net.pair_length_mm[f as usize / 2]);
            if d1 == d {
                d1 += 1;
            }
            if d1 > limit_mm {
                continue;
            }
            let cur = &mut best_edge[f as usize];
            if d1 < *cur {
                if *cur == i32::MAX {
                    touched_edges.push(f);
                }
                *cur = d1;
                heap.push(d1, f);
            }
        }
    }
    let mut out = Vec::new();
    for &e in touched_edges.iter() {
        let v = net.edge_to(e as usize);
        let d = std::mem::replace(&mut best_edge[e as usize], i32::MAX);
        if best_vertex[v] == i32::MAX {
            out.push((v as u32, 0));
        }
        best_vertex[v] = best_vertex[v].min(d);
    }
    touched_edges.clear();
    for (v, d) in out.iter_mut() {
        *d = std::mem::replace(&mut best_vertex[*v as usize], i32::MAX);
    }
    out.sort_unstable();
    out
}

/// Keep the nearest transfer per pattern within 1 km. Scenarios supply the
/// layer's own list (a scenario leaves out the patterns it left without
/// trips, which a build from the changed feeds would not have).
pub(crate) type TransferRows = Vec<Vec<(u32, i32)>>;

/// Compile at one metre per second and mark origins that can encounter
/// fixed costs. Other speeds only recompute marked rows.
pub(crate) fn find_transfers_on(
    layer: &TransitLayer,
    patterns_for_stop: &[Vec<u32>],
    net: &StreetNetwork,
) -> (TransferRows, Vec<bool>) {
    // A build has no request token and cannot return a partial table.
    let Ok(result) = transfer_costs(layer, patterns_for_stop, net, 1000, None, || {
        Ok::<_, std::convert::Infallible>(())
    });
    result
}

pub(crate) fn transfer_costs<E>(
    layer: &TransitLayer,
    patterns_for_stop: &[Vec<u32>],
    net: &StreetNetwork,
    speed_mms: i32,
    reuse: Option<(&TransferRows, &[bool])>,
    mut checkpoint: impl FnMut() -> Result<(), E>,
) -> Result<(TransferRows, Vec<bool>), E> {
    checkpoint()?;
    let n = layer.stop_ids.len();
    // stopForStreetVertex: TIntIntHashMap(nStops, 0.5), keys = stop vertices
    // inserted in stop order (unlinked stops put key -1, skipped later).
    let mut by_vertex = TroveIntKeys::with_capacity(n, 0.5);
    use crate::street::stops::StopIndex;
    for &v in layer.stop_vertex.iter() {
        by_vertex.insert(v);
    }
    let vertex_order: Vec<i32> = by_vertex.iteration_order().filter(|&v| v != -1).collect();
    // Position of each stop vertex in that order, and the stop it maps to.
    let pos_of_vertex = StopIndex::new(&vertex_order, |_| true);
    let order_stop: Vec<u32> = {
        let stops = StopIndex::new(&layer.stop_vertex, |_| true);
        vertex_order
            .iter()
            .map(|&v| stops.at(v as u32).expect("vertex from stop list"))
            .collect()
    };

    let n_patterns = layer.patterns.len();
    // Dense per-stop and per-pattern scratch, reset through touched lists.
    let mut dist = vec![i32::MAX; n];
    let mut best_on_pattern = vec![u32::MAX; n_patterns];
    let mut touched_patterns: Vec<u32> = Vec::new();
    let mut keep = vec![false; n];
    let mut hits: Vec<(u32, i32)> = Vec::new();

    let mut transfers = vec![Vec::new(); n];
    let mut timed = vec![false; n];
    let mut scratch = WalkScratch::new(net);
    for (s, &v) in layer.stop_vertex.iter().enumerate() {
        checkpoint()?;
        if v < 0 {
            continue;
        }
        if let Some((rows, changed)) = reuse {
            if !changed[s] {
                transfers[s].clone_from(&rows[s]);
                continue;
            }
            // The original distance pass already found a reachable
            // station edge. A walking speed does not change that prefix.
            scratch.station_costs::<false>(
                net,
                &[(v as u32, 0)],
                TRANSFER_LIMIT_MM,
                i32::MAX - 1,
                speed_mms,
            );
            timed[s] = true;
        } else {
            timed[s] = scratch.walk_cost::<false>(
                net,
                &[(v as u32, 0)],
                TRANSFER_LIMIT_MM,
                i32::MAX - 1,
                speed_mms,
            );
        }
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
        for &(k, d) in &hits {
            let stop = order_stop[k as usize];
            reached.insert(stop as i32);
            dist[stop as usize] = d;
        }
        // the source itself is not a transfer
        dist[s] = i32::MAX;
        // retainClosestStopsOnPatterns: first stop seen wins a tie
        let order: Vec<u32> = reached
            .iteration_order()
            .map(|k| k as u32)
            .filter(|&k| dist[k as usize] != i32::MAX)
            .collect();
        for &stop in &order {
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
        for &p in &touched_patterns {
            keep[best_on_pattern[p as usize] as usize] = true;
        }
        transfers[s] = order
            .iter()
            .filter(|&&t| keep[t as usize])
            .map(|&t| (t, dist[t as usize]))
            .collect();
        // reset the scratch
        for &p in &touched_patterns {
            keep[best_on_pattern[p as usize] as usize] = false;
            best_on_pattern[p as usize] = u32::MAX;
        }
        touched_patterns.clear();
        for &(k, _) in &hits {
            dist[order_stop[k as usize] as usize] = i32::MAX;
        }
    }
    Ok((transfers, timed))
}

/// Walking from stops to grid cells for a single origin. Propagate
/// only after the schedule search has settled the minimum at each stop.
pub(super) struct GridPropagation<'a> {
    pub layer: &'a TransitLayer,
    pub net: &'a StreetNetwork,
    pub grid: &'a crate::WebMercatorGrid,
    pub splits: &'a [Option<Split>],
    pub times: &'a super::raptor::StopTimes,
    pub walk_mms: i32,
    pub max_walk_s: i32,
    pub max_trip_s: i32,
    pub cancel: &'a crate::CancelToken,
}

impl GridPropagation<'_> {
    /// Hold at most 32 MiB of sample durations per worker, or one
    /// cell for unusually large sample counts in native queries.
    pub fn run(&self, direct: &[i32], mut emit: impl FnMut(usize, &mut [i32])) {
        self.run_blocks(direct, 8_388_608, &mut emit)
    }

    fn run_blocks(&self, direct: &[i32], budget: usize, emit: &mut impl FnMut(usize, &mut [i32])) {
        let n = self.times.n_iterations();
        if self.cancel.is_cancelled() || n == 0 {
            return;
        }
        let width = self.grid.width() as usize;
        let block = (budget / n).max(1);
        let mut values = Vec::with_capacity(direct.len().min(block) * n);
        let mut scratch = WalkScratch::new(self.net);
        for (i, cells) in direct.chunks(block).enumerate() {
            let start = i * block;
            let end = start + cells.len();
            values.clear();
            for &d in cells {
                values.resize(values.len() + n, d);
            }
            for (s, &v) in self.layer.stop_vertex.iter().enumerate() {
                if self.cancel.is_cancelled() {
                    return;
                }
                let first = self.times.min(s);
                if v < 0 || first >= self.max_trip_s {
                    continue;
                }
                let Some(((y0, y1), (x0, x1))) = self
                    .grid
                    .cells_in_envelope(stop_envelope(self.layer, self.net, s))
                else {
                    continue;
                };
                if y0 * width + x0 >= end || y1 * width + x1 < start {
                    continue;
                }
                // Every iteration is at least 'first'. Even the earliest arrival
                // cannot use an egress at or above either strict time bound.
                let seconds = self.max_walk_s.min(self.max_trip_s - first);
                let radius = seconds.saturating_mul(self.walk_mms);
                scratch.walk_cost::<false>(
                    self.net,
                    &[(v as u32, 0)],
                    EGRESS_LIMIT_MM,
                    radius,
                    self.walk_mms,
                );
                let times = self.times.get(s);
                for y in y0.max(start / width)..=y1.min((end - 1) / width) {
                    let left = (y * width + x0).max(start);
                    let right = (y * width + x1 + 1).min(end);
                    for j in left..right {
                        let Some(sp) = self.splits[j].as_ref() else {
                            continue;
                        };
                        let Some(mm) = egress_cost(
                            scratch.distance(sp.vertex0),
                            scratch.distance(sp.vertex1),
                            sp,
                        ) else {
                            continue;
                        };
                        let e = mm / self.walk_mms;
                        if e >= seconds {
                            continue;
                        }
                        let k = (j - start) * n;
                        for (dst, &t) in values[k..k + n].iter_mut().zip(times) {
                            let candidate = t.saturating_add(e);
                            if candidate < self.max_trip_s && candidate < *dst {
                                *dst = candidate;
                            }
                        }
                    }
                }
            }
            for (j, tt) in values.chunks_exact_mut(n).enumerate() {
                emit(start + j, tt);
            }
        }
    }
}

/// `(south, north, west, east)` in floating degrees.
pub(crate) type Envelope = (f64, f64, f64, f64);

/// A stop's envelope grown by the walking egress limit
/// (`GeometryUtils.expandEnvelopeFixed`).
pub(super) fn stop_envelope(layer: &TransitLayer, net: &StreetNetwork, s: usize) -> Envelope {
    stop_envelope_m(layer, net, s, EGRESS_LIMIT_M)
}

/// A stop's envelope grown by `radius_m` metres
/// (`GeometryUtils.expandEnvelopeFixed`).
pub(crate) fn stop_envelope_m(
    layer: &TransitLayer,
    net: &StreetNetwork,
    s: usize,
    radius_m: f64,
) -> Envelope {
    let v = layer.stop_vertex[s] as usize;
    let (flat, flon) = (f64::from(net.v_lat[v]), f64::from(net.v_lon[v]));
    let lat_exp = ((radius_m / EARTH_CIRCUMFERENCE_M * 360.0) * FIXED_FACTOR) as i32;
    let cos_lat = (flat.abs() / FIXED_FACTOR).to_radians().cos();
    let lon_exp = ((radius_m / EARTH_CIRCUMFERENCE_M * 360.0 / cos_lat) * FIXED_FACTOR) as i32;
    let north = (flat + f64::from(lat_exp)) / FIXED_FACTOR;
    let south = (flat - f64::from(lat_exp)) / FIXED_FACTOR;
    let east = (flon + f64::from(lon_exp)) / FIXED_FACTOR;
    let west = (flon - f64::from(lon_exp)) / FIXED_FACTOR;
    (south, north, west, east)
}

/// The egress cost to a linked point whose edge's ends are `d0` and `d1`
/// mm from the stop (`i32::MAX` where not reached), through the nearer
/// end; `None` when not finite.
#[inline]
pub(crate) fn egress_cost(d0: i32, d1: i32, sp: &Split) -> Option<i32> {
    if d0 == i32::MAX && d1 == i32::MAX {
        return None;
    }
    let via = |d: i32, along: i32| {
        if d == i32::MAX {
            i32::MAX
        } else {
            let x = d.wrapping_add(along).wrapping_add(sp.distance_to_edge_mm);
            if x < 0 {
                i32::MAX
            } else {
                x
            }
        }
    };
    let c = via(d0, sp.distance0_mm).min(via(d1, sp.distance1_mm));
    (c != i32::MAX).then_some(c)
}

#[cfg(test)]
mod station_tests;

#[cfg(test)]
mod tests {
    use super::GridPropagation;
    use crate::isochrone::linkage::grid_links;
    use crate::transit::raptor::{StopTimes, UNREACHED};
    use crate::{build_from_bytes, BuildOptions, CancelToken, Mode, WebMercatorGrid};

    #[test]
    fn fixed_seconds_and_distance_prune_different_station_labels() {
        use crate::street::{
            build::build_adjacency,
            parkride::{add_vertex_fixed, station_pair},
        };
        let mut street = crate::StreetNetwork::default();
        for v in 0..3 {
            add_vertex_fixed(&mut street, 0, v);
        }
        // Fast, long and slow, short prefixes share a final platform edge.
        station_pair(&mut street, 0, 1, 900_000, 2, false, (0, false));
        station_pair(&mut street, 0, 1, 200_000, 700, false, (1, false));
        station_pair(&mut street, 1, 2, 150_000, 5, false, (2, false));
        build_adjacency(&mut street);
        let mut scratch = super::WalkScratch::new(&street);
        for speed in [500, 1000, 2000] {
            for (physical_mm, deadline, expected) in [
                (349_999, 706, None),
                (350_000, 704, None),
                (350_000, 705, Some(705)),
                (1_000_000, 705, Some(705)),
                (1_049_999, 705, Some(705)),
                (1_050_000, 7, Some(7)),
                (1_050_000, 6, None),
            ] {
                let expected = expected.map_or(i32::MAX, |value| value * speed);
                scratch.walk_cost::<false>(
                    &street,
                    &[(0, 0)],
                    physical_mm,
                    deadline * speed,
                    speed,
                );
                assert_eq!(scratch.distance(2), expected);
                scratch.walk_cost::<true>(&street, &[(2, 0)], physical_mm, deadline * speed, speed);
                assert_eq!(scratch.distance(0), expected);
                scratch.walk_cost::<false>(
                    &street,
                    &[(2, 0)],
                    physical_mm,
                    deadline * speed,
                    speed,
                );
                assert_eq!(scratch.distance(0), i32::MAX);
            }
        }
    }

    #[test]
    fn surface_tiles_do_not_change_order_horizons_or_unreachable_iterations() {
        let network = build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "fixture.zip",
                include_bytes!("../../../../tests/fixtures/fixture.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let cancel = CancelToken::default();
        let layer = network.transit().unwrap();
        let grid = WebMercatorGrid::for_network(&network, 10).unwrap();
        let links = grid_links(network.street(), &grid, Mode::Walk, 1, &cancel).unwrap();
        let mut times = StopTimes::default();
        times.reset(layer.n_stops(), 3);
        times.set_iteration(0, &vec![89; layer.n_stops()]);
        times.set_iteration(2, &vec![599; layer.n_stops()]);
        let propagation = GridPropagation {
            layer,
            net: network.street(),
            grid: &grid,
            splits: &links,
            times: &times,
            walk_mms: 1000,
            max_walk_s: 300,
            max_trip_s: 600,
            cancel: &cancel,
        };
        let direct = vec![UNREACHED; grid.n_cells()];
        let run = |budget| {
            let mut rows = Vec::new();
            propagation.run_blocks(&direct, budget, &mut |i, tt| {
                assert_eq!(i, rows.len());
                rows.push(tt.to_vec());
            });
            rows
        };
        let whole = run(usize::MAX);
        assert!(whole.iter().any(|r| r[0] < UNREACHED));
        assert!(whole.iter().all(|r| (r[0] < 389 || r[0] == UNREACHED)
            && r[1] == UNREACHED
            && (r[2] == 599 || r[2] == UNREACHED)));
        assert_eq!(run(29), whole);
        assert_eq!(run(2), whole);
        cancel.cancel();
        assert!(run(17).is_empty());
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;
    use crate::street::link::find_split;
    use crate::street::router::{access_search_from, Mode, ModeGraph, Search};

    #[test]
    fn walking_seconds_match_edge_state_search_including_slopes_and_links() {
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "city.zip",
                include_bytes!("../../../../tests/fixtures/fixture.zip"),
            )],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let mut street = graph.street().clone();
        for changed in [false, true] {
            if changed {
                street.edge_slope = (0..street.n_edges())
                    .map(|e| match e % 3 {
                        0 => -0.65,
                        1 => 0.3,
                        _ => 1.15,
                    })
                    .collect();
                for (e, f) in street.edge_flags.iter_mut().enumerate() {
                    if e % 5 == 1 {
                        *f |= LINK;
                    }
                    if e % 13 == 2 {
                        *f &= !ALLOWS_PEDESTRIAN;
                    }
                }
                for v in street.pair_length_mm.iter_mut().step_by(13) {
                    *v = 0;
                }
            }
            let mut candidates = Vec::new();
            let mut points: Vec<_> = (0..13)
                .map(|i| {
                    find_split(
                        &street,
                        38.9 + 0.001 * (i % 11) as f64,
                        -77.05 + 0.0017 * i as f64,
                        Mode::Walk,
                        &mut candidates,
                    )
                })
                .collect();
            points.push(None);
            let mut compact = WalkScratch::new(&street);
            let mut reference = Search::new(&street);
            let mut actual = Vec::new();
            let mut expected = Vec::new();
            for speed in [1.01, 3.6, 4.7, 9.0] {
                let mode = ModeGraph::with_speeds(&street, Mode::Walk, speed, 12., 2);
                for limit in [1, 60, 301, 1200] {
                    for start in points.iter().flatten() {
                        access_search_from(
                            &street,
                            &mode,
                            None,
                            start,
                            &points,
                            limit,
                            &mut reference,
                            &mut expected,
                        );
                        compact.access(
                            &street,
                            start,
                            &points,
                            (speed * 5. / 18.) as f32,
                            limit,
                            &mut actual,
                        );
                        for (v, &t) in reference.vertex_time().iter().enumerate() {
                            assert_eq!(
                                compact.distance(v as u32),
                                t,
                                "vertex {v}, speed {speed}, limit {limit}, changed {changed}"
                            );
                        }
                        assert_eq!(actual, expected);
                    }
                }
            }
        }
    }
}
