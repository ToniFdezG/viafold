// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Walking transfer radii and destination linkage. Only the stop-to-stop
//! transfers survive graph compilation. See last_mile.rs for point egress.

use super::TransitLayer;
use crate::jcompat::TroveIntKeys;
use crate::street::flags::{ALLOWS_PEDESTRIAN, LINK};
use crate::street::geom::FIXED_FACTOR;
use crate::street::link::Split;
use crate::street::router::RadixHeap;
use crate::street::StreetNetwork;

/// Transfer search limit (R5 `TRANSFER_DISTANCE_LIMIT_METERS`), inclusive.
pub const TRANSFER_LIMIT_MM: i32 = 1_000_000;
/// Egress tree limit (R5 `WALK_DISTANCE_LIMIT_METERS`), inclusive.
pub const EGRESS_LIMIT_MM: i32 = 2_000_000;
const EGRESS_LIMIT_M: f64 = 2000.0;
/// R5 `SphericalDistanceLibrary.EARTH_CIRCUMFERENCE_METERS`.
const EARTH_CIRCUMFERENCE_M: f64 = 40_041.438_5 * 1000.0;

/// Buffers for a walking distance tree, reused from tree to tree.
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

/// a walking distance tree with reused buffers. The distances are shortest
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
pub(crate) fn find_transfers_on(
    layer: &TransitLayer,
    patterns_for_stop: &[Vec<u32>],
    net: &StreetNetwork,
) -> Vec<Vec<(u32, i32)>> {
    let n = layer.stop_ids.len();
    // stopForStreetVertex: TIntIntHashMap(nStops, 0.5), keys = stop vertices
    // inserted in stop order (unlinked stops put key -1, skipped later).
    let mut by_vertex = TroveIntKeys::with_capacity(n, 0.5);
    let mut stop_of_vertex = std::collections::HashMap::new();
    for (s, &v) in layer.stop_vertex.iter().enumerate() {
        by_vertex.insert(v);
        stop_of_vertex.insert(v, s as u32); // a later put overwrites
    }
    let vertex_order: Vec<i32> = by_vertex.iteration_order().filter(|&v| v != -1).collect();
    // Position of each stop vertex in that order, and the stop it maps to.
    let max_v = vertex_order.iter().copied().max().unwrap_or(0).max(0) as usize;
    let mut pos_of_vertex = vec![u32::MAX; max_v + 1];
    let order_stop: Vec<u32> = vertex_order
        .iter()
        .enumerate()
        .map(|(k, &v)| {
            pos_of_vertex[v as usize] = k as u32;
            stop_of_vertex[&v]
        })
        .collect();

    let n_patterns = layer.patterns.len();
    // Dense per-stop and per-pattern scratch, reset through touched lists.
    let mut dist = vec![i32::MAX; n];
    let mut best_on_pattern = vec![u32::MAX; n_patterns];
    let mut touched_patterns: Vec<u32> = Vec::new();
    let mut keep = vec![false; n];
    let mut hits: Vec<(u32, i32)> = Vec::new();

    let mut transfers = vec![Vec::new(); n];
    let mut scratch = TreeScratch::new(net);
    for (s, &v) in layer.stop_vertex.iter().enumerate() {
        if v < 0 {
            continue;
        }
        let tree = walk_distance_tree_with(net, v as usize, TRANSFER_LIMIT_MM, &mut scratch);
        // getReachedStops: a TIntIntHashMap filled in stopForStreetVertex
        // order, i.e. the stop vertices of the tree within the limit, sorted
        // by their position in `vertex_order`.
        hits.clear();
        hits.extend(tree.iter().filter_map(|&(v, d)| {
            if d > TRANSFER_LIMIT_MM {
                return None;
            }
            match pos_of_vertex.get(v as usize) {
                Some(&k) if k != u32::MAX => Some((k, d)),
                _ => None,
            }
        }));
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
    transfers
}

/// A surface already covers a complete grid. Stream one forward stop
/// tree at a time and distribute distances to intersecting grid cells.
/// This avoids a reverse search at every vertex of a dense city grid.
pub(crate) fn egress_tables_grid(
    layer: &TransitLayer,
    net: &StreetNetwork,
    grid: &crate::WebMercatorGrid,
    dest_splits: &[Option<Split>],
    convert: impl Fn(i32) -> Option<i32>,
    cancel: &crate::CancelToken,
) -> Option<Vec<Vec<(u32, i32)>>> {
    let mut out = vec![Vec::new(); grid.n_cells()];
    let width = grid.width() as usize;
    let mut scratch = TreeScratch::new(net);
    let mut dist = vec![i32::MAX; net.n_vertices()];
    for (s, &v) in layer.stop_vertex.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        if v < 0 {
            continue;
        }
        let Some(((y0, y1), (x0, x1))) = grid.cells_in_envelope(stop_envelope(layer, net, s))
        else {
            continue;
        };
        let tree = walk_distance_tree_with(net, v as usize, EGRESS_LIMIT_MM, &mut scratch);
        for &(vertex, d) in &tree {
            dist[vertex as usize] = d;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = y * width + x;
                let Some(sp) = dest_splits[p].as_ref() else {
                    continue;
                };
                if let Some(c) =
                    egress_cost(dist[sp.vertex0 as usize], dist[sp.vertex1 as usize], sp)
                        .and_then(&convert)
                {
                    out[p].push((s as u32, c));
                }
            }
        }
        for (vertex, _) in tree {
            dist[vertex as usize] = i32::MAX;
        }
    }
    (!cancel.is_cancelled()).then_some(out)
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
