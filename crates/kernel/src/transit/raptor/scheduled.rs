// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! One scheduled round on the dated selection. Keep the vehicle's
//! original clocks while riding, including dwell at intermediate calls.

#[cfg(test)]
mod tests;

use super::{
    shorter_access_or_transfer_leg, stop_was_updated, BitSet, Order, Pattern, State, Worker,
    MINIMUM_BOARD_WAIT_SEC,
};
use crate::transit::events::TripClocks;
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};

#[derive(Clone, Copy)]
struct Boarding<'a> {
    rank: usize,
    times: TripClocks<'a>,
    stop: i32,
    time: i32,
}

struct Group<'g, 'a, const INTERLEAVED: bool>(&'g [TripClocks<'a>]);

impl<'a, const INTERLEAVED: bool> Group<'_, 'a, INTERLEAVED> {
    /// Find the first feasible trip in arrival order. Each group is
    /// nonempty and all stop counts were verified during selection.
    fn board<const P: bool>(
        &self,
        pattern: &Pattern,
        pos: usize,
        earliest: i32,
        aboard: Option<Boarding<'a>>,
    ) -> Option<Boarding<'a>> {
        let departure = |trip: &TripClocks<'_>| trip.departures(pattern.stops.len())[pos];
        let trips = self.0;
        // Each earlier departure is bounded by the most recent one in
        // its subsequence. This predicate is monotone even across dwell.
        let can_board = |i: usize| {
            departure(&trips[i]) > earliest
                || (INTERLEAVED && i > 0 && departure(&trips[i - 1]) > earliest)
        };
        let rank = if let Some(b) = aboard {
            // Only a retained path can benefit from boarding this trip
            // again. Otherwise search just the earlier ranks.
            let mut rank = if P { b.rank } else { b.rank.checked_sub(1)? };
            if !can_board(rank) {
                return None;
            }
            while rank > 0 && can_board(rank - 1) {
                rank -= 1;
            }
            rank
        } else {
            if !can_board(trips.len() - 1) {
                return None;
            }
            // The first feasible prefix ends at an actual qualifying
            // departure, including when a later trip leaves earlier.
            let (mut lo, mut hi) = (0, trips.len() - 1);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if can_board(mid) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            lo
        };
        let times = trips[rank];
        let time = departure(&times);
        if time == i32::MAX {
            return None;
        }
        Some(Boarding {
            rank,
            times,
            stop: pattern.stops[pos] as i32,
            time,
        })
    }
}

impl Worker<'_> {
    pub(super) fn scheduled_round<const P: bool>(
        &self,
        states: &mut [State<P>],
        r: usize,
        patterns: &mut BitSet,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        self.patterns_to_explore(
            states,
            r - 1,
            &self.filtered.running_scheduled,
            true,
            patterns,
        );
        for pi in patterns.ones() {
            let Some(running) = &self.filtered.patterns[pi] else {
                continue;
            };
            self.through_round(states, r, pi);
            let pattern = &self.layer.patterns[pi];
            let trips = &self.filtered.scheduled[running.scheduled.clone()];
            if trips.is_empty() {
                continue;
            }
            // Every group has the same stops, permissions and input state.
            let Some(first) = pattern
                .stops
                .iter()
                .position(|&s| stop_was_updated(states, r - 1, s as usize, true))
            else {
                continue;
            };
            let mut run =
                |slice| self.scan_group(states, r, pi, pattern, Group::<false>(slice), first);
            match &running.order {
                Order::Natural(_) => run(trips),
                Order::Interleaved(_) => {
                    self.scan_group(states, r, pi, pattern, Group::<true>(trips), first)
                }
                Order::Split(plan) => {
                    let mut start = 0;
                    for (n, &cut) in plan.cuts.iter().enumerate() {
                        cancel.check_every(n + 1, RECORDS_PER_CHECK)?;
                        run(&trips[start..cut as usize]);
                        start = cut as usize;
                    }
                    run(&trips[start..]);
                }
                Order::Scan(_) => {
                    for (n, trip) in trips.chunks(1).enumerate() {
                        cancel.check_every(n, RECORDS_PER_CHECK)?;
                        run(trip);
                    }
                }
            }
        }
        Ok(())
    }

    fn scan_group<const P: bool, const INTERLEAVED: bool>(
        &self,
        states: &mut [State<P>],
        r: usize,
        pi: usize,
        pattern: &Pattern,
        group: Group<'_, '_, INTERLEAVED>,
        first: usize,
    ) {
        let (input, output) = states.split_at_mut(r);
        let prior = &input[r - 1];
        let state = &mut output[0];
        let mut aboard: Option<Boarding<'_>> = None;
        for (pos, &stop) in pattern.stops.iter().enumerate().skip(first) {
            let stop = stop as usize;
            if let Some(b) = aboard {
                let t = b.times.arrival(pos);
                // The overall best includes walking, so it is never later
                // than the best transit arrival.
                if t < state.best_nt[stop] && pattern.dropoffs[pos] {
                    state.set_time_at_stop(stop, t, pi as i32, b.stop, b.time, false);
                }
                // Only a retained path can benefit from reboarding the first
                // vehicle in this group with a shorter access or transfer.
                if !P && b.rank == 0 {
                    continue;
                }
            }
            if !prior.updated.get(stop) || !pattern.pickups[pos] || pos + 1 == pattern.stops.len() {
                continue;
            }
            let earliest = prior.best[stop] + MINIMUM_BOARD_WAIT_SEC;
            let Some(next) = group.board::<P>(pattern, pos, earliest, aboard) else {
                continue;
            };
            // On the same trip, only a shorter access or transfer
            // can change the walk/wait breakdown for retained paths
            // (FastRaptorWorker.java:602-617).
            if aboard.is_none_or(|b| {
                next.rank != b.rank
                    || (P && shorter_access_or_transfer_leg(input, r - 1, stop, b.stop as usize))
            }) {
                aboard = Some(next);
            }
        }
    }
}
