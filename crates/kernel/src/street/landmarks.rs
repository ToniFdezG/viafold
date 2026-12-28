// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Landmark lower bounds for car searches toward a destination (the "ALT"
//! bounds of A* search): the car times from a few vertices (landmarks) to
//! every vertex and from every vertex to them, on a graph of the network's
//! car edges that costs each edge its whole seconds and nothing else (no
//! turn costs, no turn restrictions, no rule against two links in a row).
//! A car path in the point-to-point search costs at least as much (each
//! step there is the same whole seconds plus a turn cost of 0 or more, and
//! the rules only forbid steps), so by the triangle inequality the times
//! give a lower bound of the time from any vertex to any other:
//! `d(v, x) >= d(L, x) - d(L, v)` and `d(v, x) >= d(v, L) - d(x, L)`.
//!
//! Built once per network, on the first car search toward a destination
//! (see [`super::p2p::CarBound`]): two searches per landmark over the car
//! edges, deterministic (landmarks chosen far apart, ties to the lowest
//! vertex). Two bytes per vertex and landmark in each direction.

use super::flags::ALLOWS_CAR;
use super::labels::cms_to_ms;
use super::router::RadixHeap;
use super::StreetNetwork;

/// Number of landmarks.
const K: usize = 8;

/// Stored for a vertex the landmark does not reach (or that does not reach
/// it).
const UNREACHED: u16 = u16::MAX;
/// Stored for a time of `SATURATED` seconds or more, which is not known
/// exactly: a term that would need it exactly is left out.
const SATURATED: u16 = u16::MAX - 1;

#[derive(Debug, Clone, Default)]
pub(crate) struct Landmarks {
    /// Landmarks kept (0 when the network has no car edge).
    k: usize,
    /// Per vertex `v`, `2 * k` entries at `v * 2 * k`: the time from each
    /// landmark to `v`, then from `v` to each landmark (seconds, see
    /// `UNREACHED` and `SATURATED`).
    dist: Vec<u16>,
}

/// The whole seconds of directed edge `e` by car, as the point-to-point
/// search counts them before turn costs (`ceil(length / speed)`); 0 for an
/// edge with no speed.
fn car_seconds(net: &StreetNetwork, e: usize) -> u32 {
    let speed = cms_to_ms(net.edge_speed_cms[e]);
    if speed <= 0.0 {
        return 0;
    }
    let s = (f64::from(net.pair_length_mm[e / 2]) / 1000.0 / f64::from(speed)).ceil();
    if s.is_finite() && s >= 0.0 {
        s.min(f64::from(u32::MAX / 4)) as u32
    } else {
        0
    }
}

/// Car times from `source` to every vertex (`forward`) or from every
/// vertex to `source`, `u32::MAX` where unreached.
fn search(
    net: &StreetNetwork,
    secs: &[u32],
    source: usize,
    forward: bool,
    dist: &mut [u32],
    heap: &mut RadixHeap,
) {
    dist.fill(u32::MAX);
    heap.clear();
    dist[source] = 0;
    heap.push_unsigned(0, source as u32);
    while let Some((d, v)) = heap.pop_unsigned() {
        let v = v as usize;
        if d > dist[v] {
            continue;
        }
        for e in net.edges(v, !forward) {
            let e = e as usize;
            if net.edge_flags[e] & ALLOWS_CAR == 0 {
                continue;
            }
            let w = if forward {
                net.edge_to(e)
            } else {
                net.edge_from(e)
            };
            let nd = d.saturating_add(secs[e]);
            if nd < dist[w] {
                dist[w] = nd;
                heap.push_unsigned(nd, w as u32);
            }
        }
    }
}

fn stored(d: u32) -> u16 {
    if d == u32::MAX {
        UNREACHED
    } else {
        d.min(u32::from(SATURATED)) as u16
    }
}

impl Landmarks {
    pub(crate) fn of(net: &StreetNetwork) -> Landmarks {
        let n = net.n_vertices();
        // vertices a car can leave or enter
        let on_car = |v: usize| {
            net.out_edges(v)
                .iter()
                .copied()
                .chain(net.in_edges(v))
                .any(|e| net.edge_flags[e as usize] & ALLOWS_CAR != 0)
        };
        let car_vertices: Vec<usize> = (0..n).filter(|&v| on_car(v)).collect();
        if car_vertices.is_empty() {
            return Landmarks::default();
        }
        // a start near the middle of the car vertices' box, then landmarks
        // each as far by car as possible from those already chosen
        let (mut lat0, mut lat1, mut lon0, mut lon1) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        for &v in &car_vertices {
            let (la, lo) = (i64::from(net.v_lat[v]), i64::from(net.v_lon[v]));
            lat0 = lat0.min(la);
            lat1 = lat1.max(la);
            lon0 = lon0.min(lo);
            lon1 = lon1.max(lo);
        }
        let (clat, clon) = ((lat0 + lat1) / 2, (lon0 + lon1) / 2);
        let start = *car_vertices
            .iter()
            .min_by_key(|&&v| {
                let dy = i64::from(net.v_lat[v]) - clat;
                let dx = i64::from(net.v_lon[v]) - clon;
                (dy * dy + dx * dx, v)
            })
            .expect("not empty");
        // the farthest from the chosen ones: `nearest[v]` is the least time
        // from a chosen landmark (or the start) to `v`, in both directions
        // Write the final two-byte rows as each search finishes. Keep
        // full-width distances through selection and until compression.
        // No rounding or saturation affects the choice of a landmark.
        let width = K.min(car_vertices.len() - 1);
        if width == 0 {
            return Landmarks::default();
        }
        let secs: Vec<u32> = (0..net.n_edges()).map(|e| car_seconds(net, e)).collect();
        let mut nearest = vec![u32::MAX; n];
        let mut scratch = vec![u32::MAX; n];
        let mut heap = RadixHeap::default();
        let mut dist = vec![UNREACHED; n * 2 * width];
        for forward in [true, false] {
            search(net, &secs, start, forward, &mut scratch, &mut heap);
            for (best, &d) in nearest.iter_mut().zip(&scratch) {
                *best = (*best).min(d);
            }
        }
        let mut k = 0;
        for i in 0..width {
            // Ties go to the first vertex in network order.
            let mut best: Option<(u32, usize)> = None;
            for &v in &car_vertices {
                let d = nearest[v];
                if d != u32::MAX && d > 0 && best.is_none_or(|(bd, _)| d > bd) {
                    best = Some((d, v));
                }
            }
            let Some((_, landmark)) = best else { break };
            for (forward, column) in [(true, i), (false, width + i)] {
                search(net, &secs, landmark, forward, &mut scratch, &mut heap);
                for ((best, &d), row) in nearest
                    .iter_mut()
                    .zip(&scratch)
                    .zip(dist.chunks_exact_mut(2 * width))
                {
                    *best = (*best).min(d);
                    row[column] = stored(d);
                }
            }
            k += 1;
        }
        // Tiny or disconnected components can run out of distinct
        // landmarks. Move the two halves of each row toward the front.
        if k != width {
            for part in 0..n * 2 {
                let start = part * width;
                dist.copy_within(start..start + k, part * k);
            }
            dist.truncate(n * 2 * k);
            dist.shrink_to_fit();
        }
        Landmarks { k, dist }
    }

    /// The landmark times of vertex `v` (empty without landmarks).
    #[inline]
    pub(crate) fn row(&self, v: usize) -> &[u16] {
        &self.dist[v * 2 * self.k..(v + 1) * 2 * self.k]
    }

    /// A lower bound of the car seconds from vertex `v` to the vertex of
    /// `target` (its row): the largest of the landmarks' bounds that are
    /// known, 0 when none is.
    #[inline]
    pub(crate) fn lower_bound(&self, v: usize, target: &[u16]) -> i32 {
        let k = self.k;
        let row = self.row(v);
        let mut best = 0i32;
        for i in 0..k {
            // from the landmark: d(L, x) - d(L, v)
            let (lx, lv) = (target[i], row[i]);
            if lv < SATURATED && lx != UNREACHED {
                best = best.max(i32::from(lx) - i32::from(lv));
            }
            // to the landmark: d(v, L) - d(x, L)
            let (vl, xl) = (row[k + i], target[k + i]);
            if xl < SATURATED && vl != UNREACHED {
                best = best.max(i32::from(vl) - i32::from(xl));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Reverse;

    fn grid() -> StreetNetwork {
        crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[],
            &crate::BuildOptions::default(),
        )
        .unwrap()
        .street()
        .clone()
    }

    /// Independent all-pairs reference on a small directed graph.
    fn all_pairs(net: &StreetNetwork) -> Vec<Vec<u32>> {
        let n = net.n_vertices();
        let mut d = vec![vec![u32::MAX; n]; n];
        for (v, row) in d.iter_mut().enumerate() {
            row[v] = 0;
        }
        for e in 0..net.n_edges() {
            if net.edge_flags[e] & ALLOWS_CAR != 0 {
                let cell = &mut d[net.edge_from(e)][net.edge_to(e)];
                *cell = (*cell).min(car_seconds(net, e));
            }
        }
        for mid in 0..n {
            for a in 0..n {
                if d[a][mid] == u32::MAX {
                    continue;
                }
                for b in 0..n {
                    d[a][b] = d[a][b].min(d[a][mid].saturating_add(d[mid][b]));
                }
            }
        }
        d
    }

    /// Compute every landmark independently from the uncompressed table.
    fn verify(net: &StreetNetwork) -> Landmarks {
        let actual = Landmarks::of(net);
        let d = all_pairs(net);
        let n = d.len();
        let cars: Vec<_> = (0..n)
            .filter(|&v| (0..n).any(|w| w != v && d[v][w].min(d[w][v]) != u32::MAX))
            .collect();
        if cars.is_empty() {
            assert_eq!(actual.k, 0);
            assert!(actual.dist.is_empty());
            return actual;
        }
        let midpoint = |axis: &[i32]| {
            let coords = cars.iter().map(|&v| i64::from(axis[v]));
            (coords.clone().min().unwrap() + coords.max().unwrap()) / 2
        };
        let (y, x) = (midpoint(&net.v_lat), midpoint(&net.v_lon));
        let center = *cars
            .iter()
            .min_by_key(|&&v| {
                (i64::from(net.v_lat[v]) - y).pow(2) + (i64::from(net.v_lon[v]) - x).pow(2)
            })
            .unwrap();
        let mut selected = vec![center];
        for _ in 0..K {
            let next = cars
                .iter()
                .filter_map(|&v| {
                    let score = selected
                        .iter()
                        .map(|&w| d[v][w].min(d[w][v]))
                        .min()
                        .unwrap();
                    (score > 0 && score != u32::MAX).then_some((score, Reverse(v)))
                })
                .max();
            let Some((_, Reverse(w))) = next else { break };
            selected.push(w);
        }
        let chosen = &selected[1..];
        assert_eq!(actual.k, chosen.len());
        assert_eq!(actual.dist.len(), 2 * n * chosen.len());
        for (v, times) in d.iter().enumerate() {
            let row = actual.row(v);
            for (i, &w) in chosen.iter().enumerate() {
                assert_eq!(row[i], stored(d[w][v]));
                assert_eq!(row[chosen.len() + i], stored(times[w]));
            }
            for (w, &time) in times.iter().enumerate() {
                let bound = actual.lower_bound(v, actual.row(w));
                assert!(bound >= 0 && bound as u32 <= time);
            }
        }
        actual
    }

    #[test]
    fn directed_car_bounds_match_full_width_distances() {
        let mut net = grid();
        assert_eq!(verify(&net).k, K);
        net.forget_kept();
        // One-way streets, free links and distances beyond both the
        // u16 storage limit and the maximum positive signed queue key.
        for e in 0..net.n_edges() {
            if e == 3 || net.edge_from(e) == 0 || net.edge_to(e) == 0 {
                net.edge_flags[e] &= !ALLOWS_CAR;
            }
            net.edge_speed_cms[e] = if e == 4 { 0 } else { 1 };
        }
        net.pair_length_mm.fill(i32::MAX);
        let d = all_pairs(&net);
        assert!(d
            .iter()
            .flatten()
            .any(|&v| v < u32::MAX && v > i32::MAX as u32));
        let lm = verify(&net);
        assert!(lm.dist.contains(&SATURATED));
        assert!(lm.dist.contains(&UNREACHED));
    }

    #[test]
    fn compact_rows_after_running_out_of_reachable_landmarks() {
        let mut net = grid();
        net.forget_kept();
        net.edge_flags.fill(0);
        verify(&net);
        let (a, b) = (net.edge_from(0), net.edge_to(0));
        let other = (2..net.n_edges())
            .find(|&e| {
                [net.edge_from(e), net.edge_to(e)]
                    .iter()
                    .all(|&v| v != a && v != b)
            })
            .unwrap();
        net.edge_flags[0] = ALLOWS_CAR;
        net.edge_flags[other] = ALLOWS_CAR;
        assert_eq!(verify(&net).k, 1);
        net.edge_speed_cms.fill(0);
        assert_eq!(verify(&net).k, 0);
    }
}
