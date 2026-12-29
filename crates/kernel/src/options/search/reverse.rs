//! Predict a deadline query's last feasible departure with a reverse
//! timetable scan. The result is a probe, never a journey. Always check
//! it against the full forward search, including actual transfer walks,
//! change rules, fare limits and the requested route criteria.
use super::{CancelToken, Network, PatternRun, StopLeg};
use crate::options::TimingPolicy;
use crate::transit::layer::Pattern;
use crate::RouteError;

mod headway;
mod through;

const UNREACHED: i32 = i32::MIN;

/// Latest boarding over all ride counts, for one destination and window.
/// Access times, direct paths and first boarding slack are origin specific.
pub(crate) struct DepartureTable {
    board: Box<[i32]>,
    alight: Box<[i32]>,
    /// First round reaching a stop, independent of later clock improvements.
    remaining: Box<[u8]>,
}

impl DepartureTable {
    pub(crate) const BYTES_PER_STOP: usize = 2 * size_of::<i32>() + size_of::<u8>();

    /// A passenger needs both a feasible clock and enough boardings.
    /// The two optimistic limits need not come from the same itinerary.
    #[inline]
    pub(super) fn can_alight(&self, stop: u32, departure: i32, left: i64) -> bool {
        let s = stop as usize;
        self.alight[s] >= departure && i64::from(self.remaining[s]) <= left
    }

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
            // The shared boarding row represents first boardings.
            // A transfer with a positive margin may use its last excluded
            // second for an expected half wait. Relax the check by that
            // second if a zero first margin could have hidden it.
            let relax = timing.allow_estimates && !timing.full_headway && timing.board_slack_s == 0;
            timing.transfer_slack_s.saturating_sub(u16::from(relax))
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
    /// is free. Skip the hint for invalid running times. Refinement
    /// handles every network.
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
            start..=deadline,
            cancel,
            None,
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
        let mut remaining = Vec::new();
        let done = self.reverse(
            egress,
            start..=deadline,
            cancel,
            Some(&mut remaining),
            UNREACHED,
            |board| {
                if let Some(times) = &mut table {
                    for (latest, &t) in times.iter_mut().zip(board) {
                        *latest = (*latest).max(t);
                    }
                } else {
                    table = Some(board.into());
                }
                UNREACHED
            },
        )?;
        Ok(done.map(|(_, latest)| DepartureTable {
            board: table.unwrap_or_default(),
            alight: latest.into_boxed_slice(),
            remaining: remaining.into_boxed_slice(),
        }))
    }

    fn reverse(
        &self,
        egress: &[StopLeg],
        window: std::ops::RangeInclusive<i32>,
        cancel: &CancelToken,
        mut remaining: Option<&mut Vec<u8>>,
        mut best: i32,
        mut observe: impl FnMut(&[i32]) -> i32,
    ) -> Result<Option<(i32, Vec<i32>)>, RouteError> {
        cancel.check()?;
        let Some(graph) = &self.graph else {
            return Ok(None);
        };
        let (start, deadline) = window.into_inner();
        if start == deadline {
            return Ok(None);
        }
        let timing = self.cfg.timing;
        let n = self.layer.stop_ids.len();
        if let Some(row) = &mut remaining {
            row.resize(n, 0);
        }
        let mut latest = vec![UNREACHED; n];
        let mut board = vec![UNREACHED; n];
        let mut half = headway::HalfWaits::default();
        let mut chains = self
            .links
            .sources()
            .next()
            .map(|_| through::Chains::default());
        let mut marked = vec![false; self.runs.len()];
        let mut improve =
            |latest: &mut [i32], marked: &mut [bool], stop: u32, at: i32, round: usize| {
                let s = stop as usize;
                if at >= start && at > latest[s] {
                    // A later round can improve the clock but never the minimum
                    // number of rides. Counts above 255 remain a lower bound.
                    if latest[s] == UNREACHED {
                        if let Some(row) = &mut remaining {
                            row[s] = u8::try_from(round).unwrap_or(u8::MAX);
                        }
                    }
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
                0,
            );
        }
        for round in 1..=self.cfg.max_rides {
            cancel.check()?;
            if !marked.contains(&true) {
                break;
            }
            board.fill(UNREACHED);
            half.clear();
            let mut scan = Round {
                latest: &latest,
                board: &mut board,
                timing,
                start: start.max(best),
                deadline,
            };
            if let Some(chains) = &mut chains {
                scan.through(self, &marked, cancel, chains)?;
            }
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
                let pat = &self.layer.patterns[p];
                if !run.freq.is_empty() {
                    scan.frequency(pat, run, cancel, &mut half)?;
                }
                if run.sched.is_empty() {
                    continue;
                }
                if run.fifo && (timing.allow_estimates || run.strict_fifo) {
                    scan.ordered(pat, run);
                } else {
                    scan.general(pat, run, cancel)?;
                }
            }
            let (first, transfers) = half.finish(&mut board, timing);
            best = best.max(observe(first));
            if round == self.cfg.max_rides {
                break;
            }
            for (s, &t) in transfers.iter().enumerate() {
                if s.is_multiple_of(128) {
                    cancel.check()?;
                }
                let at = t.saturating_sub(i32::from(timing.transfer_slack_s));
                if at < start || at <= best {
                    continue;
                }
                improve(&mut latest, &mut marked, s as u32, at, round);
                let before_walk = at.saturating_sub(self.connection(s as u32));
                for &(from, secs) in graph.incoming_walks(s) {
                    let leave = before_walk
                        .saturating_sub(secs)
                        .saturating_sub(self.connection(from));
                    improve(&mut latest, &mut marked, from, leave, round);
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

    /// With overtaking or different evidence on each vehicle, inspect
    /// individual trips. Only the previous round can supply an exit.
    fn general(
        &mut self,
        p: &Pattern,
        run: &PatternRun,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        // A trip may have to leave at an earlier call even when the last
        // possible exit is closed on that vehicle. Keep both the furthest
        // position and the loosest clock across all eligible exits.
        let mut last = 0;
        let mut until = UNREACHED;
        for (j, &s) in p.stops.iter().enumerate().skip(1) {
            let at = self.latest[s as usize];
            if at >= self.start && p.dropoffs[j] {
                last = j;
                until = until.max(at);
            }
        }
        if last == 0 {
            return Ok(());
        }
        let allow = self.timing.allow_estimates;
        let equal = self.timing.equal_stops;
        for (i, &id) in run.sched.iter().enumerate() {
            if i.is_multiple_of(256) {
                cancel.check()?;
            }
            let trip = &p.trips[id as usize];
            // Reverse probes require a graph with nonnegative running
            // and dwell times for the selected interpolation policy.
            if trip.clock(0, true, equal) > until || trip.clock(last, false, equal) < self.start {
                continue;
            }
            let mut usable = false;
            for (j, &s) in p.stops[..=last].iter().enumerate().rev() {
                let s = s as usize;
                if !usable {
                    usable = p.dropoffs[j]
                        && self.latest[s] >= self.start
                        && self.latest[s] >= trip.clock(j, false, equal)
                        && (allow || trip.published(j, false));
                } else if p.pickups[j] && (allow || trip.published(j, true)) {
                    let time = trip.clock(j, true, equal);
                    if time < self.start {
                        break;
                    }
                    self.board[s] = self.board[s].max(time);
                }
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests;
