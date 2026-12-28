//! Predict a deadline query's last feasible departure with a reverse
//! timetable scan. The result is a probe, never a journey. Always check
//! it against the full forward search, including actual transfer walks,
//! change rules, fare limits and the requested route criteria.
use super::{CancelToken, Network, PatternRun, StopLeg};
use crate::options::TimingPolicy;
use crate::transit::layer::Pattern;
use crate::RouteError;

const UNREACHED: i32 = i32::MIN;

/// Latest boarding over all ride counts, for one destination and window.
/// Access times, direct paths and first boarding slack are origin specific.
pub(crate) struct DepartureTable {
    board: Box<[i32]>,
    alight: Box<[i32]>,
}

impl DepartureTable {
    /// An alighting can finish by egress, another boarding, or a
    /// directed transfer. An access or transfer already made must
    /// board again. Extra restrictions can only tighten these clocks.
    #[inline]
    pub(super) fn permits(&self, label: &super::Label, timing: TimingPolicy) -> bool {
        let s = label.stop as usize;
        if label.is_ride() {
            return label.time <= self.alight[s];
        }
        let slack = if label.rides == 0 {
            timing.board_slack_s
        } else {
            timing.transfer_slack_s
        };
        self.board
            .get(s)
            .is_some_and(|&last| label.time.saturating_add(i32::from(slack)) <= last)
    }

    pub(crate) fn hint(
        &self,
        access: &[StopLeg],
        direct: Option<i32>,
        start: i32,
        deadline: i32,
        slack: u16,
    ) -> Option<i32> {
        within(
            start,
            deadline,
            first_leg(&self.board, access, slack).max(direct_at(deadline, direct)),
        )
    }
}

fn first_leg(board: &[i32], access: &[StopLeg], slack: u16) -> i32 {
    if board.is_empty() {
        // With no marked service the street path can still win.
        return UNREACHED;
    }
    access
        .iter()
        .map(|a| {
            board[a.stop as usize]
                .saturating_sub(i32::from(slack))
                .saturating_sub(a.secs)
        })
        .max()
        .unwrap_or(UNREACHED)
}

fn direct_at(deadline: i32, direct: Option<i32>) -> i32 {
    direct.map_or(UNREACHED, |secs| deadline.saturating_sub(secs))
}

fn within(start: i32, deadline: i32, best: i32) -> Option<i32> {
    (start..=deadline).contains(&best).then_some(best)
}

impl Network<'_> {
    /// Each reverse round adds one boarding. A stop can be reached from
    /// the previous vehicle directly or by one directed transfer. Waiting
    /// is free. Skip the hint for headways, through services and invalid
    /// running times. Refinement handles every network.
    pub(crate) fn departure_hint(
        &self,
        access: &[StopLeg],
        egress: &[StopLeg],
        direct: Option<i32>,
        start: i32,
        deadline: i32,
        cancel: &CancelToken,
    ) -> Result<Option<i32>, RouteError> {
        let best = self.reverse(
            egress,
            start,
            deadline,
            cancel,
            direct_at(deadline, direct),
            |board| first_leg(board, access, self.cfg.timing.board_slack_s),
        )?;
        Ok(best.and_then(|(t, _)| within(start, deadline, t)))
    }

    /// Keep a clock per possible boarding stop. No origin-specific
    /// improvement can prune a round shared by other origins.
    pub(crate) fn departure_table(
        &self,
        egress: &[StopLeg],
        start: i32,
        deadline: i32,
        cancel: &CancelToken,
    ) -> Result<Option<DepartureTable>, RouteError> {
        let mut table: Option<Box<[i32]>> = None;
        let done = self.reverse(egress, start, deadline, cancel, UNREACHED, |board| {
            if let Some(times) = &mut table {
                for (latest, &t) in times.iter_mut().zip(board) {
                    *latest = (*latest).max(t);
                }
            } else {
                table = Some(board.into());
            }
            UNREACHED
        })?;
        // A later round can invalidate the entire prediction. Do not
        // serve a partial row when the reverse model cannot continue.
        Ok(done.map(|(_, latest)| DepartureTable {
            board: table.unwrap_or_default(),
            alight: latest.into_boxed_slice(),
        }))
    }

    fn reverse(
        &self,
        egress: &[StopLeg],
        start: i32,
        deadline: i32,
        cancel: &CancelToken,
        mut best: i32,
        mut observe: impl FnMut(&[i32]) -> i32,
    ) -> Result<Option<(i32, Vec<i32>)>, RouteError> {
        cancel.check()?;
        let Some(graph) = &self.graph else {
            return Ok(None);
        };
        if self.links.sources().next().is_some() || start == deadline {
            return Ok(None);
        }
        let timing = self.cfg.timing;
        let n = self.layer.stop_ids.len();
        let mut latest = vec![UNREACHED; n];
        let mut board = vec![UNREACHED; n];
        let mut marked = vec![false; self.runs.len()];
        let improve = |latest: &mut [i32], marked: &mut [bool], stop: u32, at: i32| {
            let s = stop as usize;
            if at >= start && at > latest[s] {
                latest[s] = at;
                for &p in &self.layer.patterns_for_stop[s] {
                    marked[p as usize] = true;
                }
            }
        };
        for e in egress {
            improve(
                &mut latest,
                &mut marked,
                e.stop,
                deadline.saturating_sub(e.secs),
            );
        }
        for round in 1..=self.cfg.max_rides {
            cancel.check()?;
            if !marked.contains(&true) {
                break;
            }
            board.fill(UNREACHED);
            let mut scan = Round {
                latest: &latest,
                board: &mut board,
                timing,
                start: start.max(best),
                deadline,
            };
            for (p, changed) in marked.iter_mut().enumerate() {
                if p.is_multiple_of(32) {
                    cancel.check()?;
                }
                if !std::mem::take(changed) {
                    continue;
                }
                let Some(run) = &self.runs[p] else {
                    continue;
                };
                if !run.freq.is_empty() {
                    return Ok(None);
                }
                let pat = &self.layer.patterns[p];
                if run.fifo && (timing.allow_estimates || run.strict_fifo) {
                    scan.ordered(pat, run);
                } else {
                    scan.general(pat, run, cancel)?;
                }
            }
            best = best.max(observe(&board));
            if round == self.cfg.max_rides {
                break;
            }
            for (s, &t) in board.iter().enumerate() {
                if s.is_multiple_of(128) {
                    cancel.check()?;
                }
                let at = t.saturating_sub(i32::from(timing.transfer_slack_s));
                if at < start || at <= best {
                    continue;
                }
                improve(&mut latest, &mut marked, s as u32, at);
                let before_walk = at.saturating_sub(self.connection(s as u32));
                for &(from, secs) in graph.incoming_walks(s) {
                    let leave = before_walk
                        .saturating_sub(secs)
                        .saturating_sub(self.connection(from));
                    improve(&mut latest, &mut marked, from, leave);
                }
            }
        }
        Ok(Some((best, latest)))
    }
}

/// Read only the previous round while scanning vehicles. A new boarding
/// cannot itself serve as a downstream alighting in this round.
struct Round<'a> {
    latest: &'a [i32],
    board: &'a mut [i32],
    timing: TimingPolicy,
    start: i32,
    deadline: i32,
}

impl Round<'_> {
    /// Every later trip is at least as late at every call. Once a trip
    /// qualifies, only a later trip can improve an upstream departure.
    fn ordered(&mut self, p: &Pattern, run: &PatternRun) {
        let equal = self.timing.equal_stops;
        let allow = self.timing.allow_estimates;
        let mut end = 0;
        for (j, &s) in p.stops.iter().enumerate().rev() {
            let s = s as usize;
            if end > 0 && p.pickups[j] {
                let t = &p.trips[run.sched[end - 1] as usize];
                if allow || t.published(j, true) {
                    self.board[s] = self.board[s].max(t.clock(j, true, equal));
                }
            }
            let until = self.latest[s];
            if j == 0 || !p.dropoffs[j] || until < self.start || end == run.sched.len() {
                continue;
            }
            // In strict mode the ordered scan requires identical evidence
            // across trips. This call is either usable on all or on none.
            if !allow && !p.trips[run.sched[0] as usize].published(j, false) {
                continue;
            }
            // Most upstream stops cannot catch the next later trip.
            // Test it once before searching the rest of the timetable.
            let next = &p.trips[run.sched[end] as usize];
            if next.clock(j, false, equal) <= until {
                end += 1;
                end += run.sched[end..]
                    .partition_point(|&id| p.trips[id as usize].clock(j, false, equal) <= until);
            }
        }
    }

    /// Overtaking and per-trip evidence require checking each vehicle.
    fn general(
        &mut self,
        p: &Pattern,
        run: &PatternRun,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        let Some(last) = p.stops.len().checked_sub(1) else {
            return Ok(());
        };
        let allow = self.timing.allow_estimates;
        let equal = self.timing.equal_stops;
        for (i, &id) in run.sched.iter().enumerate() {
            if i.is_multiple_of(256) {
                cancel.check()?;
            }
            let trip = &p.trips[id as usize];
            if trip.clock(0, true, equal) > self.deadline
                || trip.clock(last, false, equal) < self.start
            {
                continue;
            }
            let mut usable = false;
            for (j, &s) in p.stops.iter().enumerate().rev() {
                let s = s as usize;
                if usable && p.pickups[j] && (allow || trip.published(j, true)) {
                    self.board[s] = self.board[s].max(trip.clock(j, true, equal));
                }
                usable |= p.dropoffs[j]
                    && self.latest[s] >= trip.clock(j, false, equal)
                    && (allow || trip.published(j, false));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests;
