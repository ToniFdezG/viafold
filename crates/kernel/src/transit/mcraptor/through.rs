//! Explicit stay-seated pairs retain the fare of the first boarding.
use super::{Dominance, FareFrom, McRaptor, McState, BOARD_SLACK};

impl McRaptor<'_> {
    pub(super) fn ride_through(&mut self, pi: usize, before: &[(u32, i32)]) -> Result<(), String> {
        let layer = self.layer;
        let pat = &layer.patterns[pi];
        let links = &self.schedules.links;
        let limit = self.departure.saturating_add(self.req.max_trip_s);
        for ti in links.starts(pi as u32) {
            let t = &pat.trips[ti as usize];
            let end = pat.stops.len() - 1;
            if t.arrivals()[end] > limit {
                continue;
            }
            for pos in 0..end {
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
                    let mut memo = match self.dom {
                        Dominance::Fare(calc) => {
                            let progress =
                                calc.ride(&self.progress[s as usize], pi as i32, board_time);
                            Some((calc.bounds(&progress), progress))
                        }
                        Dominance::Suboptimal { .. } => None,
                    };
                    let start = McState {
                        time: t.arrivals()[end],
                        stop: pat.stops[end] as i32,
                        board_time,
                        back: s,
                        pattern: pi as i32,
                        trip: ti as i32,
                        round: self.round,
                        board_pos: pos as i32,
                        alight_pos: end as i32,
                        fare: memo.map(|m| m.0),
                    };
                    let back = self.arena.len() as u32;
                    // Retain a parent for itinerary recovery. A terminal
                    // without an alighting right must never enter a stop bag.
                    self.arena.push(start);
                    self.progress.push(memo.map(|m| m.1).unwrap_or_default());
                    links.try_walk((pi as u32, ti), back, |(p, u), id| {
                        let target = &layer.patterns[p as usize];
                        let trip = &target.trips[u as usize];
                        let departure = trip.departures()[0];
                        if departure > limit {
                            return Ok::<_, String>(None);
                        }
                        let mut next = None;
                        for (j, &stop) in target.stops.iter().enumerate().skip(1) {
                            let arrival = trip.arrivals()[j];
                            if arrival < departure || arrival > limit {
                                continue;
                            }
                            if target.dropoffs[j]
                                && self.add_state(
                                    stop,
                                    0,
                                    j as i32,
                                    arrival,
                                    departure,
                                    p as i32,
                                    u as i32,
                                    id,
                                    self.arena[id as usize].time,
                                    FareFrom::Ride(&mut memo),
                                )?
                            {
                                self.touched_stops.set(stop as usize);
                            }
                            if j + 1 == target.stops.len() && links.continues((p, u)) {
                                next = Some(self.arena.len() as u32);
                                self.arena.push(McState {
                                    back: id,
                                    board_time: departure,
                                    board_pos: 0,
                                    alight_pos: j as i32,
                                    stop: stop as i32,
                                    pattern: p as i32,
                                    trip: u as i32,
                                    time: arrival,
                                    ..start
                                });
                                self.progress.push(self.progress[id as usize]);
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
