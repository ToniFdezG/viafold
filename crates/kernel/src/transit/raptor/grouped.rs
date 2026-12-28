//! Time-only RAPTOR can scan identical frequency templates as a union.
//! At stop i, each vehicle has arrival base + a[i], departure base + d[i].
//! Once boarded, the smallest base dominates every larger one at all future
//! stops. Carrying the minimum is exact only for identical arrays on the
//! same pattern. Path-producing searches still need individual vehicles.

use super::{stop_was_updated, FreqMode, Offsets, Pattern, State, MINIMUM_BOARD_WAIT_SEC};
use std::collections::HashMap;

const TAME: i32 = 1 << 27;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Period {
    start: i32,
    end: i32,
    headway: i32,
}

pub(super) struct Group {
    template: usize,
    // Preserve each entry's original slot in the common random plan.
    draws: Vec<(Period, usize)>,
    // Deterministic upper bounds can ignore identical periods.
    periods: Vec<Period>,
}

pub(super) fn group(
    pattern: &Pattern,
    trips: impl ExactSizeIterator<Item = u32>,
    slots: &[usize],
) -> Vec<Group> {
    let count = trips.len();
    if count < 4 {
        return Vec::new();
    }
    let mut keys = HashMap::new();
    let mut groups = Vec::<Group>::new();
    for ti in trips {
        let template = ti as usize;
        let trip = &pattern.trips[template];
        let key = (trip.arrivals.as_slice(), trip.departures.as_slice());
        let index = *keys.entry(key).or_insert_with(|| {
            groups.push(Group {
                template,
                draws: Vec::new(),
                periods: Vec::new(),
            });
            groups.len() - 1
        });
        let g = &mut groups[index];
        // Unusual, decreasing or potentially wrapping times must follow
        // the general scan with its exact Java int semantics.
        if g.draws.is_empty()
            && (key.0.len() != pattern.stops.len()
                || key.1.len() != pattern.stops.len()
                || key.0.iter().zip(key.1).enumerate().any(|(i, (&a, &d))| {
                    a < 0 || a > d || d >= TAME || (i != 0 && a < key.1[i - 1])
                }))
        {
            return Vec::new();
        }
        for (i, entry) in trip.frequencies.iter().enumerate() {
            let period = Period {
                start: entry.start,
                end: entry.end,
                headway: entry.headway,
            };
            if period.start < 0
                || period.end < period.start
                || period.end >= TAME
                || !(1..TAME).contains(&period.headway)
            {
                return Vec::new();
            }
            g.draws.push((period, slots[template] + i));
            g.periods.push(period);
        }
    }
    if groups.len() * 2 > count {
        return Vec::new();
    }
    for g in &mut groups {
        g.periods.sort_unstable();
        g.periods.dedup();
    }
    groups
}

impl Period {
    /// Earliest boardable base. The first departure alone can be one
    /// second before readiness. Java division truncates toward zero, so
    /// the first vehicle remains available even when offset > end-start.
    #[inline]
    fn next(self, ready: i32, offset: i32) -> i32 {
        let first = self.start + offset;
        if ready <= first + 1 {
            return first;
        }
        if ready > self.end {
            return i32::MAX;
        }
        let k = (ready - 1 - first) / self.headway + 1;
        let t = first + k * self.headway;
        if t <= self.end {
            t
        } else {
            i32::MAX
        }
    }
}

impl Group {
    pub(super) fn scan<const PATHS: bool>(
        &self,
        pattern: &Pattern,
        states: &mut [State<PATHS>],
        r: usize,
        mode: FreqMode,
        offsets: &Offsets,
    ) {
        debug_assert!(!PATHS && mode != FreqMode::Expected);
        let trip = &pattern.trips[self.template];
        let random = mode == FreqMode::MonteCarlo;
        let mut earliest = i32::MAX;
        let mut aboard = i32::MAX;
        for (i, &stop) in pattern.stops.iter().enumerate() {
            let stop = stop as usize;
            if aboard != i32::MAX && pattern.dropoffs[i] {
                states[r].set_time_at_stop(stop, aboard + trip.arrivals[i], -1, -1, -1, false);
            }
            if !pattern.pickups[i] || !stop_was_updated(states, r - 1, stop, !random) {
                continue;
            }
            let ready = states[r - 1].best[stop] + MINIMUM_BOARD_WAIT_SEC - trip.departures[i];
            // Each period's earliest base is nondecreasing in readiness.
            // A later opportunity only matters if its threshold is lower
            // than every previous one. No vehicle list is materialized.
            if ready >= earliest || ready > aboard {
                continue;
            }
            earliest = ready;
            if random {
                for &(period, slot) in &self.draws {
                    aboard = aboard.min(period.next(ready, offsets.offsets[slot]));
                }
            } else {
                for p in &self.periods {
                    if ready <= p.end - p.headway {
                        aboard = aboard.min(ready.max(p.start) + p.headway);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_stop_and_every_draw_matches_the_entry_by_entry_scan() {
        use super::super::{route_stop_major, Filtered, RaptorRequest, StopTimes, TransitMode};
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "city.zip",
                include_bytes!("../../../../../tests/fixtures/dense.zip"),
            )],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let (layer, data) = graph.transit_parts().unwrap();
        let active = vec![true; layer.services.len()];
        for start in [
            27779, 27839, 27840, 27841, 28200, 28739, 28800, 28861, 29639, 29640, 29760, 30200,
        ] {
            let make = || {
                let allowed = layer
                    .allowed_patterns(&active, TransitMode::ALL, None)
                    .unwrap();
                let mut filtered = Filtered::new(layer, &active, &allowed).unwrap();
                filtered.restrict_window(layer, start, 4, 3600);
                filtered
            };
            let mut optimized = make();
            // Reusing a filter for an empty late window must leave every
            // original trip available again on a return to the morning.
            optimized.restrict_window(layer, 100000, 1, 1200);
            assert!(optimized.groups.iter().all(Vec::is_empty));
            optimized.restrict_window(layer, start, 4, 3600);
            assert!(optimized.groups.iter().any(|g| !g.is_empty()));
            let mut reference = make();
            reference.groups.clear();
            for seed in [0, 1, 7, 1729, 10101] {
                let req = RaptorRequest {
                    from_time: start,
                    time_window: 4,
                    max_rides: 3,
                    max_duration: 3600,
                    walk_mms: 1000,
                    max_walk_min: 5,
                    monte_carlo_draws: 20,
                    seed: Some(seed),
                    origin: (38.9, -77.05),
                };
                for access in [&[(0u32, 1)][..], &[(0, 100), (2, 31), (3, 255)], &[(2, 77)]] {
                    let query = |filtered: &Filtered| {
                        let mut out = StopTimes::default();
                        route_stop_major(
                            layer,
                            &data.transfers,
                            filtered,
                            access,
                            &req,
                            &crate::CancelToken::new(),
                            &mut out,
                        );
                        (out.data, out.min)
                    };
                    assert_eq!(
                        query(&optimized),
                        query(&reference),
                        "start {start}, seed {seed}"
                    );
                }
            }
        }
    }

    #[test]
    fn first_vehicle_boundary_preserves_the_reference_one_second_exception() {
        for h in [1, 2, 7, 60, 130] {
            for span in [0, 1, 7, 59, 180] {
                let p = Period {
                    start: 100,
                    end: 100 + span,
                    headway: h,
                };
                for offset in 0..h {
                    for ready in 0..400 {
                        let first = p.start + offset;
                        let n = (p.end - first) / h + 1;
                        let k = if ready - 1 <= first {
                            0
                        } else {
                            (ready - 1 - first) / h + 1
                        };
                        let expected = if k < n { first + k * h } else { i32::MAX };
                        assert_eq!(p.next(ready, offset), expected);
                    }
                }
            }
        }
    }
}
