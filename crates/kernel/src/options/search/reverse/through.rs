//! Reverse the dated on-board transitions in `search::linked`. Only a
//! first pickup and a final drop-off need to be open. The intermediate
//! terminals are vehicle events, never new off-vehicle arrival states.
use super::{CancelToken, Network, Round, RouteError};
use crate::transit::links::Vehicle;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Chains {
    seen: HashSet<Vehicle>,
    stack: Vec<Vehicle>,
}

impl Round<'_> {
    /// Seed only from a usable exit on a receiving trip. Walk back along
    /// valid dated edges until every earlier boarding has been considered.
    /// No hop in the same chain consumes another round or transfer margin.
    pub(super) fn through(
        &mut self,
        net: &Network,
        marked: &[bool],
        cancel: &CancelToken,
        chains: &mut Chains,
    ) -> Result<(), RouteError> {
        let equal = self.timing.equal_stops;
        let allow = self.timing.allow_estimates;
        let mut work = 0usize;
        let mut checkpoint = || {
            work += 1;
            if work.is_multiple_of(256) {
                cancel.check()?;
            }
            Ok::<_, RouteError>(())
        };
        chains.seen.clear();
        for (p, &changed) in marked.iter().enumerate() {
            if !changed {
                continue;
            }
            let pat = &net.layer.patterns[p];
            for v @ (_, id) in net.links.receiving(p as u32) {
                checkpoint()?;
                let trip = &pat.trips[id as usize];
                let start = trip.clock(0, true, equal);
                if start < self.start
                    || start > self.deadline
                    || (!allow && !trip.published(0, true))
                {
                    continue;
                }
                for (j, &s) in pat.stops.iter().enumerate().skip(1) {
                    checkpoint()?;
                    if pat.dropoffs[j]
                        && self.latest[s as usize] >= trip.clock(j, false, equal)
                        && (allow || trip.published(j, false))
                    {
                        chains.stack.push(v);
                        break;
                    }
                }
            }
        }
        while let Some((p, id)) = chains.stack.pop() {
            let at = net.layer.patterns[p as usize].trips[id as usize].clock(0, true, equal);
            for v @ (q, t) in net.links.before((p, id)) {
                checkpoint()?;
                let pat = &net.layer.patterns[q as usize];
                let trip = &pat.trips[t as usize];
                let last = pat.stops.len() - 1;
                let end = trip.clock(last, false, equal);
                if end > at || end < self.start || (!allow && !trip.published(last, false)) {
                    continue;
                }
                // A fixed trip has exactly one set of upstream clocks.
                // Mark it only after establishing a feasible continuation.
                if !chains.seen.insert(v) {
                    continue;
                }
                for (j, &s) in pat.stops[..last].iter().enumerate() {
                    checkpoint()?;
                    if pat.pickups[j] && (allow || trip.published(j, true)) {
                        let time = trip.clock(j, true, equal);
                        let board = &mut self.board[s as usize];
                        *board = (*board).max(time);
                    }
                }
                if trip.clock(0, true, equal) >= self.start && (allow || trip.published(0, true)) {
                    chains.stack.push(v);
                }
            }
        }
        Ok(())
    }
}
