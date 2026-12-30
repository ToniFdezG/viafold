// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Boarding and alighting on a pattern of scheduled trips. Preserve
//! the original trip order, including at a repeated stop.

use super::timetable::Timetable;
use super::{fare_no_worse, FareFrom, McRaptor, Memo, BOARD_SLACK};
use crate::fares::FareBounds;
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};

/// A state on board along a pattern with a [`Timetable`]: what the scratch
/// maps hold for it, beside it.
#[derive(Debug, Clone, Copy)]
struct Rider {
    /// The state, and its time.
    s: u32,
    s_time: i32,
    /// Trip among the running trips and its boarding time.
    k: u32,
    board_time: i32,
    /// It boarded at the pattern's last visit to its stop.
    at_last_visit: bool,
    /// A state that boarded the same trip before it, at the last visit to
    /// its own stop, offers states no worse than this one's at every stop
    /// (see [`McRaptor::ride_timetable`]).
    shadowed: bool,
    memo: Memo,
}

#[derive(Default)]
pub(super) struct ScheduledScan {
    states: Vec<Rider>,
    /// Per running trip, fares that can dominate another boarding.
    shadow: Vec<Vec<FareBounds>>,
    /// Trips whose lists need clearing before the next pattern.
    shadow_trips: Vec<u32>,
}

/// The trip order is significant even if another vehicle overtakes it.
/// Short rows need only the check in the outer loop.
#[inline]
fn first_later(
    departures: &[i32],
    earliest: i32,
    cancel: &CancelToken,
) -> Result<Option<usize>, RouteError> {
    for (block, clocks) in departures.chunks(RECORDS_PER_CHECK).enumerate() {
        if block > 0 {
            cancel.check()?;
        }
        if let Some(i) = clocks.iter().position(|&d| d > earliest) {
            return Ok(Some(block * RECORDS_PER_CHECK + i));
        }
    }
    Ok(None)
}

impl McRaptor<'_> {
    /// One pattern of [`McRaptor::ride_patterns`] from its timetable: what
    /// the loop there does for a pattern that runs by schedule only (the
    /// frequency branches and the mixed-pattern error cannot be reached
    /// for it), reading the same times from the timetable.
    ///
    /// - Getting off: every trip is scheduled, so the state arrives at
    ///   `trip.arrivals[pos]` having boarded at
    ///   `trip.departures[board_pos]`; these are `arrivals[pos * n + k]`
    ///   and `departures[board_pos * n + k]` for the `k`-th running trip.
    /// - Getting on: R5 takes the first trip of the pattern, in its order,
    ///   that runs on the date and leaves the stop after the state's time
    ///   plus the slack. The timetable has the running trips in that
    ///   order: the first `k` with `departures[pos * n + k]` after it.
    ///
    /// R5 keeps the trip and the board position of the states on board in
    /// maps keyed by the state, where a later boarding of the same state
    /// replaces an earlier one, for every copy of the state on board. A
    /// state boards only at its own stop (the candidates at a position are
    /// the best states of that position's stop, each once), so that
    /// happens only where the pattern comes back to a stop. Here each
    /// state on board carries its own trip and boarding time
    /// ([`Rider`]), and a boarding at such a position rewrites those of
    /// the state's earlier copies, with their fare memo emptied.
    ///
    /// A state on board is left behind once it can only be refused for
    /// the rest of the pattern. R5 keeps it on board to the last stop and
    /// offers a new state at every stop. The state on board `s` is dropped
    /// at `pos` when all of these hold:
    ///
    /// 1. it boarded at the pattern's last visit to its stop, so the state
    ///    does not board again further on and its trip `k` (and the fare
    ///    of what it offers, its memo) is the same at every later
    ///    position. (A state that boarded at an earlier visit of a stop
    ///    the pattern comes back to stays on board whatever its time: a
    ///    second boarding there would change its trip.)
    /// 2. `pos >= settled[k]`: the arrivals of trip `k` do not decrease
    ///    from `pos` to the end of the pattern, so the state offered at
    ///    `pos` and at every later position `q` has a time
    ///    `arrivals[q * n + k] >= arrivals[pos * n + k]`.
    /// 3. one of:
    ///    - (a) its arrival at `pos` is later than `limit` (the end of the
    ///      window plus the longest trip, the same for the whole search):
    ///      `add_state` refuses such a state in its first statement;
    ///    - (b) with the fare list, its arrival at `pos` is not before the
    ///      time of `s` and either is later than the draw's `max_clock`
    ///      or the fare of what it offers, already worked out, is over
    ///      `max_fare`. The remaining arrivals will pass the chronology
    ///      check and fail the same time or fare test before insertion.
    ///    - (c) with the fare list and exact fares, its arrival at `pos` is
    ///      not before the time of `s` and it is shadowed: a state `a`
    ///      boarded the same trip `k` before it (it comes earlier in the
    ///      order of the states on board), at the last visit to its own
    ///      stop, and the fare `a` offers is no worse than the fare this
    ///      one offers ([`fare_no_worse`]). At `pos` and at every later
    ///      position both offer a state of the same time (the trip's
    ///      arrival), `a` first. Call the two states offered at a stop
    ///      `A` and `B`: `betterOrEqual(A, B)`, at every such stop. Then
    ///      offering `B` changes nothing:
    ///
    ///      - `betterOrEqual` is transitive when fares are exact (what is
    ///        paid less the value of the allowance is not a wrapped
    ///        number, [`crate::fares::FareCalculator::exact_within`]) since the value of
    ///        an allowance is never negative: with `X >= A` and `A >= B`,
    ///        by the first rule both times `X.paid <= A.paid - A.value <=
    ///        A.paid <= B.paid - B.value`; by the first then the second,
    ///        `X.paid <= A.paid - A.value <= B.paid - B.value` (`A` pays no
    ///        more and holds no less); by the second then the first,
    ///        `X.paid <= A.paid <= B.paid - B.value`; by the second both
    ///        times, each of its comparisons is transitive. The same shows
    ///        `A.paid - A.value <= B.paid - B.value`.
    ///      - No state of a list is better than or equal to another of the
    ///        same list: a state enters only after a scan of the whole
    ///        list that removed those it is better than or equal to and
    ///        found none better than or equal to it.
    ///      - If `A` was offered to a list, the list has from then on a
    ///        state `X >= A`: `A` itself or the state that refused it; and
    ///        `X` leaves a list only in the scan of a state `C >= X`,
    ///        which then enters (`C >= A`) or is refused by a state
    ///        `F >= C >= A` that stays.
    ///      - So when `B` is offered to that list, with `X >= A >= B`: its
    ///        scan stops at `X` at the latest, refused; and it removes
    ///        nothing on the way, for a state `O` with `B >= O` would have
    ///        `X >= O`, two states of one list.
    ///      - `A` and `B`, both off a vehicle, are offered to the same two
    ///        lists of the stop. When `A` is not offered to them, `B` is
    ///        also refused. Both respect chronology. They have the same
    ///        arrival time. Whenever the consumed fare of `A` exceeds
    ///        `max_fare`, so does that of `B`.
    ///      - When `a` has itself been left behind, by (a) or (b) its
    ///        offers would be refused on grounds that refuse `B` too, as
    ///        just shown, and by (c) it is shadowed by a state whose fare
    ///        is no worse than its own, hence than this one's.
    ///
    /// In every case the remaining states are offered in the same order.
    pub(super) fn ride_timetable(
        &mut self,
        pat: usize,
        table: &Timetable,
        before: &[(u32, i32)],
        scan: &mut ScheduledScan,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        let layer = self.layer;
        let n = table.settled.len();
        let arrivals = table.times.arrivals();
        let departures = table.times.departures();
        // `add_state`'s first test
        let limit = self.req.to_time.wrapping_add(self.req.max_trip_s);
        let max_clock = self.departure.wrapping_add(self.req.max_trip_s);
        let max_fare = self.req.max_fare;
        let over =
            |memo: &Memo| matches!(memo, Some((f, _)) if f.paid.wrapping_sub(f.value) > max_fare);
        // (c): the fares that can shadow, per trip
        let shadowing = self.exact_fares.then_some(self.calc);
        let ScheduledScan {
            states,
            shadow,
            shadow_trips,
        } = scan;
        for k in shadow_trips.drain(..) {
            shadow[k as usize].clear();
        }
        if shadow.len() < n {
            shadow.resize(n, Vec::new());
        }
        states.clear();
        let pattern = &layer.patterns[pat];
        for (pos, &stop) in pattern.stops.iter().enumerate() {
            cancel.check_every(pos + 1, RECORDS_PER_CHECK)?;
            let at = pos * n;
            // Pass through closed calls without losing riders already on board.
            if pattern.dropoffs[pos] {
                let mut kept = 0;
                for r in 0..states.len() {
                    cancel.check_every(r + 1, RECORDS_PER_CHECK)?;
                    let mut rider = states[r];
                    let k = rider.k as usize;
                    let arrival = arrivals[at + k];
                    if rider.at_last_visit
                        && pos as u32 >= table.settled[k]
                        && (arrival > limit
                            || (arrival >= rider.s_time
                                && (arrival > max_clock || over(&rider.memo) || rider.shadowed)))
                    {
                        continue;
                    }
                    let added = self.add_state(
                        stop,
                        arrival,
                        FareFrom::Ride {
                            prior: (rider.s, rider.s_time),
                            pattern: pat as i32,
                            board_time: rider.board_time,
                            memo: &mut rider.memo,
                        },
                    );
                    states[kept] = rider;
                    kept += 1;
                    if added? {
                        self.touched_stops.set(stop as usize);
                    }
                }
                states.truncate(kept);
            }
            if !pattern.pickups[pos] {
                continue;
            }
            let (from, to) = self.before_range[stop as usize];
            let visit = table.visit(pos);
            for &(s, s_time) in &before[from as usize..to as usize] {
                let earliest = s_time.wrapping_add(BOARD_SLACK);
                if let Some(k) = first_later(&departures[at..at + n], earliest, cancel)? {
                    // `trip.departures[board_pos]` of the generic loop
                    let board_time = departures[at + k];
                    if visit.earlier {
                        for earlier in states.iter_mut().filter(|r| r.s == s) {
                            earlier.k = k as u32;
                            earlier.board_time = board_time;
                            earlier.memo = None;
                        }
                    }
                    let at_last_visit = !visit.later;
                    let mut memo = None;
                    let mut shadowed = false;
                    if let Some(calc) = shadowing {
                        // The fare for the current boarding, reused at the
                        // first stop that needs it
                        let p = calc.ride(&self.progress[s as usize], pat as i32, board_time);
                        let f = calc.bounds(&p);
                        memo = Some((f, p));
                        if at_last_visit {
                            let seen = &mut shadow[k];
                            if seen.iter().any(|a| fare_no_worse(a, &f)) {
                                shadowed = true;
                            } else {
                                // this one shadows whatever those it is
                                // no worse than would (transitivity)
                                if seen.is_empty() {
                                    shadow_trips.push(k as u32);
                                }
                                seen.retain(|o| !fare_no_worse(&f, o));
                                seen.push(f);
                            }
                        }
                    }
                    states.push(Rider {
                        s,
                        s_time,
                        k: k as u32,
                        board_time,
                        at_last_visit,
                        shadowed,
                        memo,
                    });
                }
            }
        }
        Ok(())
    }
}

#[test]
fn the_first_later_trip_keeps_pattern_order_across_blocks() {
    let mut row = vec![70; RECORDS_PER_CHECK * 3 + 1];
    let running = CancelToken::new();
    assert_eq!(first_later(&row, 70, &running), Ok(None));
    let interrupted = CancelToken::new();
    interrupted.cancel();
    assert_eq!(
        first_later(&row, 70, &interrupted),
        Err(RouteError::Cancelled)
    );
    for i in (0..row.len()).rev() {
        row[i] = 72;
        assert_eq!(first_later(&row, 70, &running), Ok(Some(i)));
        row[i] = 71;
    }
}

#[cfg(test)]
mod tests;
