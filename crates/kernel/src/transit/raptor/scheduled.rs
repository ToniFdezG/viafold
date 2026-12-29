// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! One scheduled round on the dated selection. Keep the vehicle's
//! original clocks while riding, including dwell at intermediate calls.

#[cfg(test)]
mod tests;

use super::{
    shorter_access_or_transfer_leg, stop_was_updated, Pattern, RunningTrips, State, Worker,
    MINIMUM_BOARD_WAIT_SEC,
};
use crate::transit::events::EventTimes;

#[derive(Clone, Copy)]
struct Boarding<'a> {
    rank: usize,
    times: &'a EventTimes,
    stop: i32,
    time: i32,
}

impl RunningTrips {
    /// Select the first qualifying departure, preserving selection order
    /// on ties. The stop count was checked when the selection was built.
    fn board<'a>(
        &self,
        pattern: &'a Pattern,
        pos: usize,
        earliest: i32,
        aboard: Option<Boarding<'a>>,
    ) -> Option<Boarding<'a>> {
        if aboard.is_some_and(|b| earliest >= b.times.at(pos, true)) {
            return None;
        }
        let calls = |trip: u32| &pattern.trips[trip as usize].times;
        let departure = |trip| calls(trip).at(pos, true);
        let trips = &self.scheduled;
        let rank = if self.overtakes {
            // A later run may have an earlier departure. Do not binary
            // search or reorder the underlying runs.
            let mut best = None;
            let mut first = i32::MAX;
            for (i, &trip) in trips.iter().enumerate() {
                let t = departure(trip);
                if earliest < t && t < first {
                    best = Some(i);
                    first = t;
                }
            }
            best?
        } else if let Some(current) = aboard {
            // The current trip qualifies. Only its predecessors can win.
            let mut rank = current.rank;
            while rank > 0 && departure(trips[rank - 1]) > earliest {
                rank -= 1;
            }
            rank
        } else {
            let rank = trips.partition_point(|&trip| departure(trip) <= earliest);
            if departure(*trips.get(rank)?) == i32::MAX {
                return None;
            }
            rank
        };
        let times = calls(trips[rank]);
        Some(Boarding {
            rank,
            times,
            stop: pattern.stops[pos] as i32,
            time: times.at(pos, true),
        })
    }
}

impl Worker<'_> {
    pub(super) fn scheduled_round<const P: bool>(&self, states: &mut [State<P>], r: usize) {
        let patterns =
            self.patterns_to_explore(states, r - 1, &self.filtered.running_scheduled, true);
        for pi in patterns {
            let Some(running) = &self.filtered.patterns[pi] else {
                continue;
            };
            self.through_round(states, r, pi);
            let pattern = &self.layer.patterns[pi];
            let mut aboard: Option<Boarding<'_>> = None;
            for (pos, &stop) in pattern.stops.iter().enumerate() {
                let stop = stop as usize;
                if let Some(b) = aboard.filter(|_| pattern.dropoffs[pos]) {
                    states[r].set_time_at_stop(
                        stop,
                        b.times.at(pos, false),
                        pi as i32,
                        b.stop,
                        b.time,
                        false,
                    );
                }
                if !pattern.pickups[pos] || !stop_was_updated(states, r - 1, stop, true) {
                    continue;
                }
                let earliest = states[r - 1].best[stop] + MINIMUM_BOARD_WAIT_SEC;
                let Some(next) = running.board(pattern, pos, earliest, aboard) else {
                    continue;
                };
                // On the same trip, only a shorter access or transfer
                // can change the walk/wait breakdown for retained paths
                // (FastRaptorWorker.java:602-617).
                if aboard.is_none_or(|b| {
                    next.rank != b.rank
                        || (P
                            && shorter_access_or_transfer_leg(states, r - 1, stop, b.stop as usize))
                }) {
                    aboard = Some(next);
                }
            }
        }
    }
}
