// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! One scheduled round on the dated selection. Keep the vehicle's
//! original clocks while riding, including dwell at intermediate calls.

#[cfg(test)]
mod tests;

use super::{
    shorter_access_or_transfer_leg, stop_was_updated, Pattern, RunningTrips, State, Worker,
    MINIMUM_BOARD_WAIT_SEC,
};
use crate::transit::events::TripClocks;

#[derive(Clone, Copy)]
struct Boarding<'a> {
    rank: usize,
    times: TripClocks<'a>,
    stop: i32,
    time: i32,
}

impl<'a> RunningTrips<'a> {
    /// Select the first qualifying departure, preserving selection order
    /// on ties. The stop count was checked when the selection was built.
    fn board(
        &self,
        pattern: &Pattern,
        pos: usize,
        earliest: i32,
        aboard: Option<Boarding<'a>>,
    ) -> Option<Boarding<'a>> {
        let departure = |trip: &TripClocks<'_>| trip.departures(pattern.stops.len())[pos];
        if aboard.is_some_and(|b| earliest >= departure(&b.times)) {
            return None;
        }
        let rank = self.order.first(
            pos,
            earliest,
            aboard.map(|b| b.rank),
            &self.scheduled,
            departure,
        )?;
        let times = self.scheduled[rank];
        Some(Boarding {
            rank,
            times,
            stop: pattern.stops[pos] as i32,
            time: departure(&times),
        })
    }
}

impl Worker<'_> {
    pub(super) fn scheduled_round<const P: bool>(&self, states: &mut [State<P>], r: usize) {
        let patterns =
            self.patterns_to_explore(states, r - 1, &self.filtered.running_scheduled, true);
        for pi in patterns.ones() {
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
                        b.times.arrival(pos),
                        pi as i32,
                        b.stop,
                        b.time,
                        false,
                    );
                }
                if !stop_was_updated(states, r - 1, stop, true)
                    || !pattern.pickups[pos]
                    || pos + 1 == pattern.stops.len()
                {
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
