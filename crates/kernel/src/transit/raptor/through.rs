//! Same-vehicle relaxations in the current RAPTOR round. The main scan
//! remains responsible for ordinary alightings on the first pattern.
use super::{stop_was_updated, Arc, Leg, State, Worker, MINIMUM_BOARD_WAIT_SEC};

/// Path-only predecessor, shared across branches and alighting stops.
pub(super) struct Trail {
    leg: Leg,
    parent: Option<Arc<Trail>>,
}

impl Trail {
    pub(super) fn append_reversed(&self, out: &mut Vec<Leg>, transfer: i32) {
        let mut current = self;
        while let Some(prev) = current.parent.as_deref() {
            out.push(current.leg);
            current = prev;
        }
        out.push(Leg {
            transfer_time: transfer,
            ..current.leg
        });
    }
}

// Long GTFS chains must not use the call stack on destruction.
impl Drop for Trail {
    fn drop(&mut self) {
        let mut previous = self.parent.take();
        while let Some(mut t) = previous.and_then(Arc::into_inner) {
            previous = t.parent.take();
        }
    }
}

impl Worker<'_> {
    pub(super) fn through_round<const P: bool>(
        &self,
        states: &mut [State<P>],
        r: usize,
        pi: usize,
    ) {
        let links = &self.filtered.links;
        let pat = &self.layer.patterns[pi];
        for t in links.starts(pi as u32) {
            let trip = &pat.trips[t as usize];
            let end = pat.stops.len() - 1;
            let limit = states[r].departure + states[r].max_duration;
            if trip.arrivals()[end] >= limit {
                continue;
            }
            let Some(i) = (0..end).find(|&i| {
                let s = pat.stops[i] as usize;
                pat.pickups[i]
                    && stop_was_updated(states, r - 1, s, true)
                    && trip.departures()[i]
                        > states[r - 1].best[s].saturating_add(MINIMUM_BOARD_WAIT_SEC)
                    && trip.departures()[i] <= trip.arrivals()[end]
            }) else {
                continue;
            };
            let start = P.then(|| {
                Arc::new(Trail {
                    parent: None,
                    leg: Leg {
                        pattern: pi as u32,
                        board_stop: pat.stops[i],
                        alight_stop: pat.stops[end],
                        board_time: trip.departures()[i],
                        ride_time: trip.arrivals()[end] - trip.departures()[i],
                        transfer_time: 0,
                        stay_seated: false,
                        linked: Some((t, i as u32, end as u32)),
                    },
                })
            });
            links.walk((pi as u32, t), start, |(p, u), parent| {
                let next = &self.layer.patterns[p as usize];
                let vehicle = &next.trips[u as usize];
                let departure = vehicle.departures()[0];
                if departure >= limit {
                    return None;
                }
                let trace = |j: usize| {
                    Arc::new(Trail {
                        parent: parent.clone(),
                        leg: Leg {
                            pattern: p,
                            board_stop: next.stops[0],
                            alight_stop: next.stops[j],
                            board_time: departure,
                            ride_time: vehicle.arrivals()[j] - departure,
                            transfer_time: 0,
                            stay_seated: true,
                            linked: Some((u, 0, j as u32)),
                        },
                    })
                };
                let mut onward = None;
                for (j, &stop) in next.stops.iter().enumerate().skip(1) {
                    let s = stop as usize;
                    let a = vehicle.arrivals()[j];
                    if a < departure || a >= limit {
                        continue;
                    }
                    let improved = next.dropoffs[j]
                        && a < states[r].best_nt[s]
                        && states[r].set_time_at_stop(
                            s,
                            a,
                            p as i32,
                            pat.stops[i] as i32,
                            trip.departures()[i],
                            false,
                        );
                    let more = j + 1 == next.stops.len() && links.continues((p, u));
                    let trail = (P && (improved || more)).then(|| trace(j));
                    if P && improved {
                        states[r]
                            .through
                            .insert(s, Arc::clone(trail.as_ref().expect("linked path")));
                    }
                    if more {
                        onward = Some(trail);
                    }
                }
                onward
            });
        }
    }
}
