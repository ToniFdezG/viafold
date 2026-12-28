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
    draws: Vec<(Period, u32)>,
    last_random: i32,
    last_bound: i32,
    // Deterministic upper bounds can ignore identical periods.
    periods: Vec<Period>,
}

pub(super) fn group(
    pattern: &Pattern,
    trips: impl ExactSizeIterator<Item = u32>,
    slots: &[usize],
) -> Vec<Group> {
    if trips.len() == 0 {
        return Vec::new();
    }
    let mut keys = HashMap::new();
    let mut groups = Vec::<Group>::new();
    for ti in trips {
        let template = ti as usize;
        let trip = &pattern.trips[template];
        let key = (trip.arrivals(), trip.departures());
        let index = *keys.entry(key).or_insert_with(|| {
            groups.push(Group {
                template,
                draws: Vec::with_capacity(trip.frequencies.len()),
                last_random: i32::MIN,
                last_bound: i32::MIN,
                periods: Vec::with_capacity(trip.frequencies.len()),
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
            let Ok(slot) = u32::try_from(slots[template] + i) else {
                return Vec::new();
            };
            // The first draw can depart as late as start + headway - 1
            // and board one second early, even beyond a short period.
            g.last_random = g
                .last_random
                .max(period.end)
                .max(period.start + period.headway);
            g.last_bound = g.last_bound.max(period.end - period.headway);
            g.draws.push((period, slot));
            g.periods.push(period);
        }
    }
    for g in &mut groups {
        g.draws.sort_unstable_by_key(|&(p, _)| p.start);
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

/// Reused across patterns in one round. The previous round does not
/// change while evaluating these vehicle templates.
#[derive(Default)]
pub(super) struct Scan {
    pickups: Vec<(usize, i32)>,
    arrivals: Vec<i32>,
}

impl Scan {
    pub(super) fn run<const PATHS: bool>(
        &mut self,
        groups: &[Group],
        pattern: &Pattern,
        states: &mut [State<PATHS>],
        r: usize,
        mode: FreqMode,
        offsets: &Offsets,
    ) {
        debug_assert!(!PATHS && mode != FreqMode::Expected);
        let random = mode == FreqMode::MonteCarlo;
        self.pickups.clear();
        let n = pattern.stops.len();
        let end = states[r].departure + states[r].max_duration;
        // Boarding at the terminal cannot improve a later call.
        for (i, &stop) in pattern.stops.iter().take(n.saturating_sub(1)).enumerate() {
            let stop = stop as usize;
            if pattern.pickups[i] && stop_was_updated(states, r - 1, stop, !random) {
                let ready = states[r - 1].best[stop] + MINIMUM_BOARD_WAIT_SEC;
                // Downstream clocks never decrease. Only the first draw
                // can board a second early at the exclusive time limit.
                if ready <= end {
                    self.pickups.push((i, ready));
                }
            }
        }
        let Some(&(first, _)) = self.pickups.first() else {
            return;
        };
        self.arrivals.clear();
        self.arrivals.resize(n, i32::MAX);
        for group in groups {
            let trip = &pattern.trips[group.template];
            let mut earliest = 1 + if random {
                group.last_random
            } else {
                group.last_bound
            };
            let mut aboard = i32::MAX;
            let mut begin = n;
            for &(i, threshold) in &self.pickups {
                let ready = threshold - trip.departures()[i];
                // An unchanged or higher threshold cannot improve any
                // period. The first departure may board one second early.
                if ready >= earliest || ready > aboard {
                    continue;
                }
                earliest = ready;
                let next = group.next(ready, aboard, random, offsets);
                if next < aboard {
                    // Alight before boarding. The old vehicle supplies
                    // the arrival at i and the new one starts at i+1.
                    if begin <= i {
                        merge(
                            &mut self.arrivals[begin..=i],
                            &trip.arrivals()[begin..=i],
                            aboard,
                        );
                    }
                    aboard = next;
                    begin = i + 1;
                }
            }
            if begin < n {
                merge(
                    &mut self.arrivals[begin..],
                    &trip.arrivals()[begin..],
                    aboard,
                );
            }
        }
        for i in first + 1..n {
            let arrival = self.arrivals[i];
            if arrival != i32::MAX && pattern.dropoffs[i] {
                states[r].set_time_at_stop(pattern.stops[i] as usize, arrival, -1, -1, -1, false);
            }
        }
    }
}

/// All clocks have passed the range checks in group(). Each group
/// contributes a constant base between two improvements. Keep minima by
/// call position so repeated visits to a stop remain independent.
#[inline]
fn merge(best: &mut [i32], offsets: &[i32], base: i32) {
    for (value, &offset) in best.iter_mut().zip(offsets) {
        *value = (*value).min(base + offset);
    }
}

impl Group {
    #[inline]
    fn next(&self, ready: i32, mut best: i32, random: bool, offsets: &Offsets) -> i32 {
        if random {
            for &(period, slot) in &self.draws {
                if period.start >= best || best < ready {
                    break;
                }
                best = best.min(period.next(ready, offsets.offsets[slot as usize]));
            }
        } else {
            for p in &self.periods {
                if p.start >= best {
                    break;
                }
                if ready <= p.end - p.headway {
                    best = best.min(ready.max(p.start) + p.headway);
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests;
