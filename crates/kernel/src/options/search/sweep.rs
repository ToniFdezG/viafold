//! A single time-only probe can answer many destinations. It must not
//! inherit a prior pair's transfer refinements or individual bounds.
#[cfg(test)]
mod tests;

use super::{Arrival, Bounds, CancelToken, Network, Probe, Search, StopLeg, Target, NONE};

/// Borrows the arena so a second probe cannot overwrite it while a
/// destination is still selecting or reading its ride chain.
pub(crate) struct Sweep<'a> {
    pub(crate) search: &'a Search,
    departure: i32,
    limit: i32,
    walk_ties: bool,
}

impl Search {
    pub(crate) fn sweep(
        &mut self,
        net: &Network,
        departure: i32,
        deadline: i32,
        access: &[StopLeg],
        bounds: &Bounds,
        cancel: &CancelToken,
    ) -> Sweep<'_> {
        debug_assert!(net.cfg.criteria.time && !net.cfg.criteria.walk && net.fare.is_none());
        self.transfer_times.clear();
        let probe = Probe {
            ceiling: None,
            departure,
            deadline: Some(deadline),
        };
        self.run_inner(net, probe, access, Target::Group(bounds), cancel);
        Sweep {
            search: self,
            departure,
            limit: (deadline - departure).min(net.cfg.max_t),
            walk_ties: net.cfg.walk_ties(),
        }
    }
}

impl Sweep<'_> {
    /// Refinements can only increase the optimistic duration. Return
    /// exactly the corrections needed for the next individual probe.
    pub(crate) fn corrections(
        &self,
        net: &Network,
        arrival: Arrival,
        mut street: impl FnMut(u32, u32) -> i32,
    ) -> Vec<super::Correction> {
        let mut changed = Vec::new();
        if !net.cfg.timing.replay_walks() && !net.layer.has_station_edges() {
            return changed;
        }
        let mut i = arrival.label;
        while i != NONE {
            let step = self.search.arena[i as usize];
            if step.step == super::Step::Transfer {
                let prior = self.search.arena[step.back as usize];
                let key = (prior.stop, step.stop);
                if net.replay_transfer(key.0, key.1) {
                    let seconds = street(key.0, key.1);
                    if net.transfer_seconds(key.0, key.1, seconds) > step.time - prior.time {
                        changed.push((key, seconds));
                    }
                }
            }
            i = step.back;
        }
        changed
    }

    /// Break equal times by boardings, then optionally time on foot,
    /// then insertion order. Use the same order within each stop and
    /// include the exit walk when comparing different stops.
    pub(crate) fn fastest(&self, egress: &[StopLeg], direct: Option<i32>) -> Option<Arrival> {
        let mut best = direct.filter(|&t| t <= self.limit).map(|total| Arrival {
            total,
            fare: 0,
            rides: 0,
            walk: total,
            label: NONE,
            egress: NONE,
        });
        let rank = |a: Arrival| {
            (
                a.total,
                a.rides,
                if self.walk_ties { a.walk } else { 0 },
                a.label,
            )
        };
        for (i, leg) in egress.iter().enumerate() {
            let id = self.search.egress_at[leg.stop as usize];
            if id == NONE {
                continue;
            }
            let l = self.search.arena[id as usize];
            let total = l
                .time
                .saturating_add(leg.secs)
                .saturating_sub(self.departure);
            if total > self.limit {
                continue;
            }
            let candidate = Arrival {
                total,
                fare: 0,
                rides: l.rides,
                walk: l.walk.saturating_add(leg.walk),
                label: id,
                egress: i as u32,
            };
            if best.is_none_or(|old| rank(candidate) < rank(old)) {
                best = Some(candidate);
            }
        }
        best
    }
}
