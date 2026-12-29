// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Lower bounds, per stop, of what is still to come on the way to the
//! destination of one pair: the least time, rides and time on foot from
//! being at a stop (off a vehicle, or about to board) to the destination,
//! each over the trips the search allows, computed backwards from the egress
//! stops. Use Dijkstra for durations and a queue of stops for boarding
//! counts. These bounds let the search drop a
//! label that cannot reach the destination within the limits, or whose
//! best possible values a trip already found dominates.
//!
//! The ride times are the least over the running vehicles of each hop
//! between consecutive stops and of each stop's dwell, which bound every
//! vehicle's times from below only when they never decrease along a trip;
//! on a network with a trip whose times do, there are no bounds (every stop
//! gets 0).

mod boardings;
mod destinations;
mod transfers;

use super::search::{Network, StopLeg};
use crate::street::router::RadixHeap;
use std::sync::Arc;

const TIME: usize = 0;
const RIDES: usize = 1;
const WALK: usize = 2;

/// Unreachable.
pub(crate) const INF: i32 = i32::MAX;

/// Lower bounds on remaining time, boardings and walking time.
/// Shared entries decode only the row read by the search.
pub(crate) struct Bounds(Storage);

enum Storage {
    /// A timetable ceiling replaces static rows for a reverse probe.
    Ceiling,
    /// Unpruned search, including timetables without a usable graph.
    Zero(usize),
    Computed(StopRows),
    Shared(Arc<destinations::Entry>),
}

struct StopRows {
    off: Vec<[i32; 3]>,
    on: Vec<[i32; 3]>,
}

impl Bounds {
    pub(crate) fn without_rows() -> Self {
        Self(Storage::Ceiling)
    }

    pub(crate) fn uses_ceiling(&self) -> bool {
        matches!(self.0, Storage::Ceiling)
    }

    pub(crate) fn none(n_stops: usize) -> Self {
        Self(Storage::Zero(n_stops))
    }

    /// The off-vehicle row bounds the rest of the trip after alighting.
    /// The other row applies when the next action must be boarding.
    #[inline]
    pub(crate) fn row(&self, stop: usize, after_ride: bool) -> Option<[i32; 3]> {
        match &self.0 {
            Storage::Ceiling => None,
            Storage::Zero(count) => (stop < *count).then_some([0; 3]),
            Storage::Computed(rows) => {
                let state = if after_ride { &rows.off } else { &rows.on };
                state.get(stop).copied()
            }
            Storage::Shared(entry) => entry.row(stop, after_ride),
        }
    }

    #[cfg(test)]
    #[track_caller]
    pub(crate) fn assert_same_rows(&self, other: &Self, stops: usize) {
        for stop in 0..stops {
            for after_ride in [true, false] {
                assert_eq!(
                    self.row(stop, after_ride).unwrap(),
                    other.row(stop, after_ride).unwrap(),
                    "stop {stop}, after ride {after_ride}"
                );
            }
        }
    }

    /// The bounds of a pair whose egress legs are `egress`.
    pub(crate) fn new(net: &Network, egress: &[StopLeg]) -> Self {
        let n = net.layer.stop_ids.len();
        let Some(g) = &net.graph else {
            return Bounds::none(n);
        };
        let mut result = {
            let mut heap = RadixHeap::default();
            let mut dist = vec![INF; g.vehicles.n_nodes];
            dijkstra::<TIME>(net, g, egress, &mut dist, &mut heap);
            let rows = |costs: &[i32]| costs.iter().map(|&time| [time, INF, 0]).collect::<Vec<_>>();
            let mut off = rows(&dist[..n]);
            let mut on = rows(&dist[n..2 * n]);
            // Reuse the queue and distances only when walking is an
            // objective. Otherwise a zero bound is sufficient.
            if net.cfg.criteria.walk {
                heap.clear();
                dist.fill(INF);
                dijkstra::<WALK>(net, g, egress, &mut dist, &mut heap);
                for s in 0..n {
                    off[s][WALK] = dist[s];
                    on[s][WALK] = dist[n + s];
                }
            }
            StopRows { off, on }
        };
        // Release the vehicle-position scratch before the stop queue.
        boardings::fill(net, g, egress, &mut result);
        Self(Storage::Computed(result))
    }
}

/// Active vehicle positions and their fastest hop and dwell times.
/// The service masks and interpolation policy fix these values.
struct Vehicles {
    /// Per stop, the `(pattern, position)` of the running patterns there.
    pos_of_stop: Vec<Vec<(u32, u32)>>,
    /// Node index of a pattern's first position (`base[p] + j`, after the
    /// two nodes of every stop); `u32::MAX` for a pattern not running.
    base: Vec<u32>,
    /// Per running pattern and position `j`: the least `arrival[j+1] -
    /// departure[j]` and `departure[j] - arrival[j]` over its vehicles.
    hop: Vec<Vec<i32>>,
    dwell: Vec<Vec<i32>>,
    /// The pattern of each vehicle-position node (from node `2 * n`).
    owner: Vec<u32>,
    n_nodes: usize,
}

/// Vehicle positions depend on the active timetable. A different
/// walking policy can also keep the incoming distances if it admits
/// the same set of walks. Each new policy starts with no destinations.
pub(crate) struct Graph {
    vehicles: Arc<Vehicles>,
    /// Per stop, the walks into it: `(from stop, millimetres)`.
    rev_transfers: Arc<transfers::Incoming>,
    walk_mms: i32,
    destinations: destinations::Destinations,
}

impl Graph {
    /// Directed transfers into a boarding stop and their optimistic seconds.
    #[inline]
    pub(super) fn incoming_walks(&self, stop: usize) -> impl Iterator<Item = (u32, i32)> + '_ {
        self.rev_transfers
            .row(stop)
            .iter()
            .map(|&(from, mm)| (from, mm / self.walk_mms))
    }

    /// Payload of the service index. Destination entries have their own budget.
    pub(super) fn payload(&self) -> usize {
        fn rows<T>(v: &Vec<Vec<T>>) -> usize {
            v.capacity() * size_of::<Vec<T>>()
                + v.iter()
                    .map(|r| r.capacity() * size_of::<T>())
                    .sum::<usize>()
        }
        let v = &self.vehicles;
        size_of::<Vehicles>()
            + rows(&v.pos_of_stop)
            + rows(&v.hop)
            + rows(&v.dwell)
            + size_of::<transfers::Incoming>()
            + self.rev_transfers.payload()
            + (v.base.capacity() + v.owner.capacity()) * size_of::<u32>()
    }

    pub(super) fn reprice(&self, net: &Network) -> Option<Graph> {
        if self.rev_transfers.reusable(net) {
            return Some(Self {
                vehicles: Arc::clone(&self.vehicles),
                rev_transfers: Arc::clone(&self.rev_transfers),
                walk_mms: net.cfg.walk_mms,
                destinations: destinations::Destinations::default(),
            });
        }
        Self::with_walks(net, Arc::clone(&self.vehicles))
    }

    /// `None` when a running vehicle's times decrease along its trip.
    pub(crate) fn new(net: &Network) -> Option<Graph> {
        let layer = net.layer;
        let n = layer.stop_ids.len();
        let mut pos_of_stop = vec![Vec::new(); n];
        let mut base = vec![u32::MAX; layer.patterns.len()];
        let mut hop = vec![Vec::new(); layer.patterns.len()];
        let mut dwell = vec![Vec::new(); layer.patterns.len()];
        let mut next = 2 * n;
        let mut owner = Vec::new();
        for (pi, run) in net.runs.iter().enumerate() {
            let Some(run) = run else { continue };
            let pat = &layer.patterns[pi];
            let len = pat.stops.len();
            let mut h = vec![i32::MAX; len];
            let mut w = vec![i32::MAX; len];
            for &t in run.sched.iter().chain(&run.freq) {
                let trip = &pat.trips[t as usize];
                for j in 0..len {
                    let dw = trip
                        .clock(j, true, net.cfg.timing.equal_stops)
                        .checked_sub(trip.clock(j, false, net.cfg.timing.equal_stops))?;
                    if dw < 0 {
                        return None;
                    }
                    w[j] = w[j].min(dw);
                    if j + 1 < len {
                        let hp = trip
                            .clock(j + 1, false, net.cfg.timing.equal_stops)
                            .checked_sub(trip.clock(j, true, net.cfg.timing.equal_stops))?;
                        if hp < 0 {
                            return None;
                        }
                        h[j] = h[j].min(hp);
                    }
                }
            }
            base[pi] = next as u32;
            next += len;
            owner.extend(std::iter::repeat_n(pi as u32, len));
            for (j, &s) in pat.stops.iter().enumerate() {
                pos_of_stop[s as usize].push((pi as u32, j as u32));
            }
            hop[pi] = h;
            dwell[pi] = w;
        }
        Self::with_walks(
            net,
            Arc::new(Vehicles {
                pos_of_stop,
                base,
                hop,
                dwell,
                owner,
                n_nodes: next,
            }),
        )
    }

    fn with_walks(net: &Network, vehicles: Arc<Vehicles>) -> Option<Graph> {
        let rev_transfers = transfers::Incoming::new(net, &vehicles)?;
        Some(Graph {
            vehicles,
            rev_transfers: Arc::new(rev_transfers),
            walk_mms: net.cfg.walk_mms,
            destinations: destinations::Destinations::default(),
        })
    }
}

/// Backward Dijkstra on stops and vehicle positions. The ride
/// criterion is retained as a differential reference in tests.
fn dijkstra<const COST: usize>(
    net: &Network,
    g: &Graph,
    egress: &[StopLeg],
    dist: &mut [i32],
    heap: &mut RadixHeap,
) {
    let layer = net.layer;
    let vehicles = &g.vehicles;
    let n = layer.stop_ids.len();
    // Every edge has nonnegative cost. A bound beyond the entire
    // request budget cannot be part of any feasible continuation.
    let cap = match COST {
        TIME => i64::from(net.cfg.max_t),
        RIDES => net.cfg.max_rides as i64,
        _ => i64::MAX,
    };
    let push = |dist: &mut [i32], heap: &mut RadixHeap, node: usize, d: i64| {
        let d = d.min(i64::from(INF - 1));
        if d <= cap && d < i64::from(dist[node]) {
            dist[node] = d as i32;
            heap.push(d as i32, node as u32);
        }
    };
    for e in egress {
        let w = match COST {
            TIME => e.secs,
            RIDES => 0,
            _ => e.walk,
        };
        push(dist, heap, e.stop as usize, i64::from(w));
    }
    while let Some((cost, node)) = heap.pop() {
        let d = i64::from(cost);
        let node = node as usize;
        if d > i64::from(dist[node]) {
            continue;
        }
        if node < n {
            // off a vehicle at stop `node`: reached by alighting there
            for &(p, j) in &vehicles.pos_of_stop[node] {
                if layer.patterns[p as usize].dropoffs[j as usize] {
                    let v = vehicles.base[p as usize] as usize + j as usize;
                    push(dist, heap, v, d);
                }
            }
        } else if node < 2 * n {
            // about to board at stop `s`: reached off a vehicle there, or by
            // walking from another stop
            let s = node - n;
            push(dist, heap, s, d);
            for (from, secs) in g.incoming_walks(s) {
                let w = if COST == RIDES { 0 } else { i64::from(secs) };
                push(dist, heap, from as usize, d + w);
            }
        } else {
            // on a vehicle of pattern p having reached position j
            let p = vehicles.owner[node - 2 * n] as usize;
            let j = node - vehicles.base[p] as usize;
            if j == 0 {
                continue;
            }
            let pat = &layer.patterns[p];
            let (h, w) = (
                i64::from(vehicles.hop[p][j - 1]),
                i64::from(vehicles.dwell[p][j - 1]),
            );
            let prev = node - 1;
            if COST == TIME {
                push(dist, heap, prev, d + w + h);
            } else {
                push(dist, heap, prev, d);
            }
            // A through rider can enter the second pattern without a
            // boarding, even when neither terminal permits street access.
            // Ignore the non-negative time between scheduled vehicles.
            if j == 1 {
                for prior in net.links.previous(p as u32) {
                    let i = prior as usize;
                    let v = vehicles.base[i] as usize + layer.patterns[i].stops.len() - 1;
                    push(dist, heap, v, if COST == TIME { d + h } else { d });
                }
            }
            if pat.pickups[j - 1] {
                let s = pat.stops[j - 1] as usize;
                let wt = match COST {
                    TIME => i64::from(net.cfg.boarding_delay_bound()) + h,
                    RIDES => 1,
                    _ => 0,
                };
                push(dist, heap, n + s, d + wt);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{
        search::{Cache, Config, Search},
        Criteria,
    };
    use crate::{build_from_bytes, BuildOptions, CancelToken, TimingPolicy};

    #[test]
    fn boarding_bounds_match_the_expanded_vehicle_graph() {
        let mut exercised = [false; 4];
        let mut seed = 0x9e3779b9_u32;
        let mut draw = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 16
        };
        for line in [
            include_bytes!("../../../../tests/fixtures/through.zip").as_slice(),
            include_bytes!("../../../../tests/fixtures/through_access.zip"),
            include_bytes!("../../../../tests/fixtures/loop_frequencies.zip"),
            include_bytes!("../../../../tests/fixtures/reboard.zip"),
            include_bytes!("../../../../tests/fixtures/dense.zip"),
            include_bytes!("../../../../tests/fixtures/station_change.zip"),
            include_bytes!("../../../../tests/fixtures/single_call.zip"),
            include_bytes!("../../../../tests/fixtures/split.zip"),
        ] {
            let graph = build_from_bytes(
                include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
                &[("west.zip", line), ("east.zip", line)],
                &BuildOptions::default(),
            )
            .unwrap();
            let (layer, _) = graph.transit_parts().unwrap();
            let n = layer.n_stops();
            for run in 0..96 {
                let allowed = (0..layer.n_patterns())
                    .map(|_| run % 3 == 0 || !draw().is_multiple_of(3))
                    .collect::<Vec<_>>();
                let active = (0..layer.n_services())
                    .map(|_| run % 3 == 0 || !draw().is_multiple_of(3))
                    .collect::<Vec<_>>();
                let mut walks = vec![Vec::new(); n];
                for row in &mut walks {
                    if run % 3 != 0 {
                        for i in 0..n {
                            if draw().is_multiple_of(7) {
                                row.push((i as u32, (draw() % 4) as i32 * 1000));
                            }
                        }
                    }
                }
                let transfers = walks.into();
                let cfg = Config {
                    timing: TimingPolicy::default(),
                    max_rides: run % 5,
                    max_t: 7200,
                    walk_mms: 1000,
                    max_transfer_mm: 2000,
                    criteria: Criteria {
                        time: true,
                        walk: run % 2 == 1,
                        transfers: false,
                        fare: false,
                    },
                    max_fare: i32::MAX,
                };
                let net = Network::new(
                    layer,
                    &transfers,
                    &allowed,
                    &active,
                    None,
                    cfg,
                    Cache::default().reader(&crate::CancelToken::new()),
                )
                .unwrap();
                let g = net.graph.as_ref().unwrap();
                let exits = (0..n)
                    .filter(|_| run % 7 != 0 && draw().is_multiple_of(3))
                    .map(|s| StopLeg {
                        stop: s as u32,
                        secs: 5,
                        walk: 5,
                    })
                    .collect::<Vec<_>>();
                let b = Bounds::new(&net, &exits);
                let mut reference = vec![INF; g.vehicles.n_nodes];
                dijkstra::<RIDES>(&net, g, &exits, &mut reference, &mut RadixHeap::default());
                for i in 0..n {
                    assert_eq!(b.row(i, true).unwrap()[RIDES], reference[i]);
                    assert_eq!(b.row(i, false).unwrap()[RIDES], reference[n + i]);
                    exercised[match reference[i] {
                        0 => 0,
                        1 => 1,
                        INF => 3,
                        _ => 2,
                    }] = true;
                }
            }
        }
        assert_eq!(exercised, [true; 4]);
    }

    #[test]
    fn bounded_and_unpruned_search_agree_at_every_stop() {
        let cancel = CancelToken::default();
        for feed in [
            include_bytes!("../../../../tests/fixtures/weekday.zip").as_slice(),
            include_bytes!("../../../../tests/fixtures/dense.zip"),
            include_bytes!("../../../../tests/fixtures/split.zip"),
        ] {
            let net = build_from_bytes(
                include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
                &[("line.zip", feed)],
                &BuildOptions::default(),
            )
            .unwrap();
            let (layer, data) = net.transit_parts().unwrap();
            let n = layer.n_stops();
            let unpruned = Bounds::none(n);
            let mut search = Search::default();
            let leg = |s| StopLeg {
                stop: s as u32,
                secs: 1,
                walk: 1,
            };
            let cache = Cache::default();
            for (rides, seconds) in [(1, 1800), (1, 1801), (2, 2100), (2, 2101), (3, 3600)] {
                for walk in [true, false] {
                    let config = Config {
                        timing: TimingPolicy::default(),
                        max_rides: rides,
                        max_t: seconds,
                        walk_mms: 1000,
                        max_transfer_mm: 300_000,
                        criteria: Criteria {
                            time: true,
                            transfers: walk,
                            walk,
                            fare: false,
                        },
                        max_fare: i32::MAX,
                    };
                    let sn = Network::new(
                        layer,
                        &data.transfers,
                        &vec![true; layer.n_patterns()],
                        &vec![true; layer.n_services()],
                        None,
                        config,
                        cache.reader(&crate::CancelToken::new()),
                    )
                    .unwrap();
                    for d in 0..n {
                        let direct = Bounds::for_pair(&sn, &[leg(d)], false, &cancel).unwrap();
                        let first = Bounds::for_pair(&sn, &[leg(d)], true, &cancel).unwrap();
                        let b = Bounds::for_pair(&sn, &[leg(d)], true, &cancel).unwrap();
                        for result in [&first, &b] {
                            result.assert_same_rows(&direct, n);
                        }
                        for o in 0..n {
                            for departure in [28499, 28500, 28738, 28739, 28858, 28859] {
                                let mut solve = |bounds: &Bounds, deadline| {
                                    let mut v = search
                                        .run(
                                            &sn,
                                            crate::options::search::Probe {
                                                ceiling: None,
                                                departure,
                                                deadline,
                                            },
                                            &[leg(o)],
                                            &[leg(d)],
                                            None,
                                            bounds,
                                            &cancel,
                                        )
                                        .iter()
                                        .map(|a| (a.total, a.rides, a.walk))
                                        .collect::<Vec<_>>();
                                    v.sort_unstable();
                                    v
                                };
                                let reference = solve(&unpruned, None);
                                assert_eq!(
                                    solve(&b, None),
                                    reference,
                                    "{o} -> {d} at {departure}, {rides} rides, {seconds} s"
                                );
                                // Compare shrinking probes against post-filtering the
                                // complete, unpruned frontier. Include the last second.
                                for slack in [0, 899, 900, 1800, 1862, 1863, 2100, 2101] {
                                    let expected = reference
                                        .iter()
                                        .copied()
                                        .filter(|v| v.0 <= slack)
                                        .collect::<Vec<_>>();
                                    assert_eq!(solve(&b,Some(departure+slack)),expected,
                                        "{o} -> {d} at {departure}, {rides} rides, {seconds} s, deadline +{slack}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn transfer_limit_is_inclusive_in_both_search_directions() {
        let line = include_bytes!("../../../../tests/fixtures/fixture.zip").as_slice();
        let network = build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[("first.zip", line), ("second.zip", line)],
            &BuildOptions::default(),
        )
        .unwrap();
        let (layer, _) = network.transit_parts().unwrap();
        let id = |name| layer.stop_ids.iter().position(|k| k == name).unwrap() as u32;
        let leg = |stop| StopLeg {
            stop,
            secs: 1,
            walk: 1,
        };
        let access = [leg(id("first:A"))];
        let egress = [leg(id("second:B"))];
        // The only path between the feeds is this directed arc. A single
        // millimetre over budget must fail even when the clock rounds down.
        for mm in [59_999, 60_000, 60_001] {
            let mut transfers = vec![Vec::new(); layer.n_stops()];
            transfers[id("first:X") as usize].push((id("second:X"), mm));
            let transfers = transfers.into();
            let sn = Network::new(
                layer,
                &transfers,
                &vec![true; layer.n_patterns()],
                &vec![true; layer.n_services()],
                None,
                Config {
                    timing: TimingPolicy::default(),
                    max_rides: 2,
                    max_t: 3600,
                    walk_mms: 1000,
                    max_transfer_mm: 60_000,
                    criteria: Criteria {
                        time: true,
                        ..Default::default()
                    },
                    max_fare: i32::MAX,
                },
                Cache::default().reader(&crate::CancelToken::new()),
            )
            .unwrap();
            let solve = |bounds: &Bounds| {
                Search::default()
                    .run(
                        &sn,
                        crate::options::search::Probe {
                            ceiling: None,
                            departure: 28500,
                            deadline: Some(30601),
                        },
                        &access,
                        &egress,
                        None,
                        bounds,
                        &CancelToken::default(),
                    )
                    .into_iter()
                    .map(|a| (a.total, a.walk, a.rides))
                    .collect::<Vec<_>>()
            };
            let expected = if mm <= 60_000 {
                vec![(2101, 2 + mm / 1000, 2)]
            } else {
                vec![]
            };
            assert_eq!(
                solve(&Bounds::none(layer.n_stops())),
                expected,
                "{mm} mm without pruning"
            );
            assert_eq!(
                solve(&Bounds::new(&sn, &egress)),
                expected,
                "{mm} mm with pruning"
            );
        }
    }

    #[test]
    fn one_second_headway_can_arrive_on_the_inclusive_last_second() {
        let network = build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "short.zip",
                include_bytes!("../../../../tests/fixtures/headways.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let (base, data) = network.transit_parts().unwrap();
        let mut layer = base.clone();
        let pat = layer
            .patterns
            .iter_mut()
            .find(|p| p.has_frequencies && p.trips.len() > 1)
            .unwrap();
        // Two adjacent platforms at the same clock, served by multiple
        // frequency templates. The expected half-headway rounds down.
        for trip in pat.trips.iter_mut() {
            trip.times.stored_mut().fill(0);
            trip.frequencies = vec![crate::transit::layer::FrequencyEntry {
                start: 0,
                end: 3600,
                headway: 1,
                exact: false,
            }];
        }
        let leg = |stop| StopLeg {
            stop,
            secs: 0,
            walk: 0,
        };
        let access = [leg(pat.stops[0])];
        let egress = [leg(pat.stops[1])];
        let sn = Network::new(
            &layer,
            &data.transfers,
            &vec![true; layer.n_patterns()],
            &vec![true; layer.n_services()],
            None,
            Config {
                timing: TimingPolicy::default(),
                max_rides: 1,
                max_t: 3600,
                walk_mms: 1000,
                max_transfer_mm: 0,
                criteria: Criteria {
                    time: true,
                    ..Default::default()
                },
                max_fare: i32::MAX,
            },
            Cache::default().reader(&crate::CancelToken::new()),
        )
        .unwrap();
        let bounds = Bounds::new(&sn, &egress);
        let mut search = Search::default();
        let mut solve = |deadline| {
            search.run(
                &sn,
                crate::options::search::Probe {
                    ceiling: None,
                    departure: 0,
                    deadline,
                },
                &access,
                &egress,
                None,
                &bounds,
                &CancelToken::default(),
            )
        };
        let ordinary = solve(None);
        assert_eq!(ordinary.len(), 1);
        assert_eq!(ordinary[0].total, 60);
        assert!(solve(Some(59)).is_empty());
        assert_eq!(solve(Some(60)), ordinary);
    }

    #[test]
    fn frequency_cutoffs_preserve_boarding_identity_and_expected_waits() {
        let network = build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "mixed.zip",
                include_bytes!("../../../../tests/fixtures/dense.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let (original, data) = network.transit_parts().unwrap();
        let mut layer = original.clone();
        let pat = layer
            .patterns
            .iter_mut()
            .find(|p| p.trips.len() > 10)
            .unwrap();
        for (i, t) in pat.trips.iter_mut().enumerate() {
            // Alternate exact and expected vehicles and change the
            // fastest trip downstream, including ties at the first stop.
            for f in &mut t.frequencies {
                f.exact = i % 4 == 0;
                // Keep one partial block in the window and move the
                // other 16 templates before it, after the active IDs
                // in the source. The indexed scan can skip a whole block.
                if i >= 8 {
                    f.start -= 7_200;
                    f.end -= 7_200;
                }
            }
            if i == 0 {
                t.times.set(2, t.arrivals()[2] + 90, t.departures()[2] + 90);
            }
        }
        let stops = pat.stops.clone();
        let bounds = Bounds::none(layer.n_stops());
        let leg = |stop| StopLeg {
            stop,
            secs: 1,
            walk: 1,
        };
        let cancel = CancelToken::default();
        for (allow_estimates, full_headway) in [(false, false), (true, false), (true, true)] {
            let config = Config {
                timing: TimingPolicy {
                    allow_estimates,
                    full_headway,
                    ..Default::default()
                },
                max_rides: 1,
                max_t: 7200,
                walk_mms: 1000,
                max_transfer_mm: 0,
                criteria: Criteria {
                    time: true,
                    ..Default::default()
                },
                max_fare: i32::MAX,
            };
            let mut net = Network::new(
                &layer,
                &data.transfers,
                &vec![true; layer.n_patterns()],
                &vec![true; layer.n_services()],
                None,
                config,
                Cache::default().reader(&crate::CancelToken::new()),
            )
            .unwrap();
            let graph = net.graph.take().unwrap();
            let mut search = Search::default();
            let mut run = |net: &Network| {
                let mut out = Vec::new();
                for (&from, &to) in [(0, 1), (1, 2), (0, 2)].map(|(i, j)| (&stops[i], &stops[j])) {
                    for departure in (27780..29900).step_by(19) {
                        for margin in [121, 540, 601, 1800, 3900] {
                            let probe = crate::options::search::Probe {
                                ceiling: None,
                                departure,
                                deadline: Some(departure + margin),
                            };
                            let answers = search.run(
                                net,
                                probe,
                                &[leg(from)],
                                &[leg(to)],
                                None,
                                &bounds,
                                &cancel,
                            );
                            out.push(
                                answers
                                    .iter()
                                    .map(|a| {
                                        (
                                            a.total,
                                            a.rides,
                                            a.walk,
                                            search.arena[a.label as usize].step,
                                        )
                                    })
                                    .collect::<Vec<_>>(),
                            );
                        }
                    }
                }
                out
            };
            // Without the running-time proof the search keeps and scans
            // every later candidate. Compare the chosen ride as well.
            let expected = run(&net);
            assert!(expected.iter().any(|r| !r.is_empty()));
            assert!(expected.iter().any(|r| r.is_empty()));
            net.graph = Some(graph);
            assert_eq!(expected, run(&net));
        }
    }
}
