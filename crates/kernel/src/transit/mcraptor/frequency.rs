// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! A boarding in a sampled frequency pattern belongs to one trip
//! template and one offset. Reboarding on a loop adds another rider.

use super::timetable::Template;
use super::{fare_no_worse, FareFrom, McRaptor, Memo, BOARD_SLACK};
use crate::fares::FareBounds;
use crate::transit::layer::FrequencyEntry;

/// A rider retained earlier in the same scan of the same template.
/// One witness per template bounds the cost of each comparison. A
/// missed comparison just leaves the later rider in the normal scan.
#[derive(Clone, Copy)]
struct Offer {
    shift: i32,
    fare: FareBounds,
}

#[derive(Default)]
pub(super) struct FrequencyScan {
    riders: Vec<FreqRider>,
    eligible: Vec<(Template, Option<Offer>)>,
}

impl FrequencyScan {
    fn reset(&mut self, templates: &[Template], limit: i32) {
        self.riders.clear();
        self.eligible.clear();
        self.eligible.extend(
            templates
                .iter()
                .filter(|t| t.earliest_arrival <= limit)
                .map(|t| (*t, None)),
        );
    }
}

/// Both endpoints of the remaining arrival sequence must admit the
/// same shift without wrapping. Between them the clocks never decrease.
/// Every offer must pass the original check against the prior state.
fn first_arrival(
    arrivals: &[i32],
    pos: usize,
    settled: u32,
    shift: i32,
    prior: i32,
) -> Option<i32> {
    let next = pos + 1;
    if next < settled as usize {
        return None;
    }
    let first = arrivals[next].checked_add(shift)?;
    arrivals.last()?.checked_add(shift)?;
    (first >= prior).then_some(first)
}

/// First offset departure at or after the boarding limit. The fare
/// matrix includes a departure exactly at the end of the period.
/// The caller has validated the headway and generated the offset.
#[inline]
pub(super) fn next_departure(first: i64, last: i64, headway: i32, earliest: i64) -> Option<i32> {
    let next = if first < earliest {
        let step = i64::from(headway);
        first + ((earliest - first + step - 1) / step) * step
    } else {
        first
    };
    if next > last {
        return None;
    }
    i32::try_from(next).ok()
}

/// The input order need not match departure order. Take the earliest
/// boardable clock without changing the order of the random draws.
#[inline]
fn first_boarding(
    periods: &[FrequencyEntry],
    local: i32,
    earliest: i64,
    offset: impl Fn(usize) -> i32,
) -> Option<i32> {
    let local = i64::from(local);
    periods
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let last = i64::from(f.end) + local;
            if earliest > last {
                return None;
            }
            let first = i64::from(f.start) + local + i64::from(offset(i));
            next_departure(first, last, f.headway, earliest)
        })
        .min()
}

/// A sampled vehicle and the time shift from its frequency template.
#[derive(Debug, Clone, Copy)]
struct FreqRider {
    s: u32,
    s_time: i32,
    trip: u32,
    shift: i32,
    board_time: i32,
    memo: Memo,
}

impl McRaptor<'_> {
    /// Each active template offers its earliest feasible departure over
    /// all its periods, including the final clock. Different templates
    /// can overtake one another. Only compare riders of the same template.
    pub(super) fn ride_frequencies(
        &mut self,
        pat: usize,
        templates: &[Template],
        before: &[(u32, i32)],
        scan: &mut FrequencyScan,
    ) -> Result<(), String> {
        let pattern = &self.layer.patterns[pat];
        let limit = self.req.to_time.wrapping_add(self.req.max_trip_s);
        scan.reset(templates, limit);
        if scan.eligible.is_empty() {
            return Ok(());
        }
        let latest = self.departure.wrapping_add(self.req.max_trip_s).min(limit);
        for (pos, &stop) in pattern.stops.iter().enumerate() {
            if pattern.dropoffs[pos] {
                for r in &mut scan.riders {
                    let t = &pattern.trips[r.trip as usize];
                    let added = self.add_state(
                        stop,
                        t.arrivals()[pos].wrapping_add(r.shift),
                        FareFrom::Ride {
                            prior: (r.s, r.s_time),
                            pattern: pat as i32,
                            board_time: r.board_time,
                            memo: &mut r.memo,
                        },
                    );
                    if added? {
                        self.touched_stops.set(stop as usize);
                    }
                }
            }
            if !pattern.pickups[pos] || pos + 1 == pattern.stops.len() {
                continue;
            }
            let (from, to) = self.before_range[stop as usize];
            for &(s, s_time) in &before[from as usize..to as usize] {
                let earliest = i64::from(s_time) + i64::from(BOARD_SLACK);
                for (template, earlier) in &mut scan.eligible {
                    if i64::from(template.latest_departure) < earliest {
                        continue;
                    }
                    let ti = template.index as usize;
                    let t = &pattern.trips[ti];
                    let local = t.departures()[pos];
                    let Some(board_time) = first_boarding(&t.frequencies, local, earliest, |e| {
                        self.offsets.get(pat, ti, e)
                    }) else {
                        continue;
                    };
                    let shift = board_time.wrapping_sub(local);
                    let mut memo = None;
                    if let Some(arrival) =
                        first_arrival(t.arrivals(), pos, template.settled, shift, s_time)
                    {
                        if arrival > latest {
                            continue;
                        }
                        let progress =
                            self.calc
                                .ride(&self.progress[s as usize], pat as i32, board_time);
                        let fare = self.calc.bounds(&progress);
                        if fare.paid.wrapping_sub(fare.value) > self.req.max_fare {
                            continue;
                        }
                        if self.exact_fares {
                            // At all later drop-offs the witness offers an
                            // earlier or equal arrival before this one.
                            // The transitivity argument in ride_timetable
                            // applies independently to both fare lists.
                            if earlier
                                .is_some_and(|x| x.shift <= shift && fare_no_worse(&x.fare, &fare))
                            {
                                continue;
                            }
                            *earlier = Some(Offer { shift, fare });
                        }
                        memo = Some((fare, progress));
                    }
                    scan.riders.push(FreqRider {
                        s,
                        s_time,
                        trip: template.index,
                        shift,
                        board_time,
                        memo,
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
