//! Explicit stay-seated pairs retain the fare of the first boarding.
use super::{FareFrom, McRaptor, BOARD_SLACK};
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};

impl McRaptor<'_> {
    pub(super) fn ride_through(
        &mut self,
        pi: usize,
        before: &[(u32, i32)],
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        let layer = self.layer;
        let pat = &layer.patterns[pi];
        let links = &self.schedules.links;
        let limit = self.departure.saturating_add(self.req.max_trip_s);
        for (i, ti) in links.starts(pi as u32).enumerate() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            let t = &pat.trips[ti as usize];
            let end = pat.stops.len() - 1;
            if t.arrivals()[end] > limit {
                continue;
            }
            for pos in 0..end {
                cancel.check_every(pos + 1, RECORDS_PER_CHECK)?;
                if !pat.pickups[pos] {
                    continue;
                }
                let board_time = t.departures()[pos];
                let (from, to) = self.before_range[pat.stops[pos] as usize];
                for &(s, time) in &before[from as usize..to as usize] {
                    if board_time <= time.saturating_add(BOARD_SLACK)
                        || board_time > t.arrivals()[end]
                    {
                        continue;
                    }
                    let progress =
                        self.calc
                            .ride(&self.progress[s as usize], pi as i32, board_time);
                    let fare = (self.calc.bounds(&progress), progress);
                    // Follow the vehicle across closed terminals without
                    // offering an alighting or retaining a path to recover.
                    links.try_walk((pi as u32, ti), t.arrivals()[end], |(p, u), at| {
                        cancel.check()?;
                        let target = &layer.patterns[p as usize];
                        let trip = &target.trips[u as usize];
                        let departure = trip.departures()[0];
                        if departure > limit {
                            return Ok::<_, RouteError>(None);
                        }
                        let mut next = None;
                        for (j, &stop) in target.stops.iter().enumerate().skip(1) {
                            cancel.check_every(j, RECORDS_PER_CHECK)?;
                            let arrival = trip.arrivals()[j];
                            if arrival < departure || arrival > limit {
                                continue;
                            }
                            if target.dropoffs[j]
                                && self.add_state(stop, arrival, FareFrom::Through { at, fare })?
                            {
                                self.touched_stops.set(stop as usize);
                            }
                            if j + 1 == target.stops.len() && links.continues((p, u)) {
                                next = Some(arrival);
                            }
                        }
                        Ok(next)
                    })?;
                }
            }
        }
        Ok(())
    }
}
