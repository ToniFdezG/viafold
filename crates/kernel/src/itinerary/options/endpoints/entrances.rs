//! An exact public entrance supplies an alternative to a street approach.
//! Keep the two trees separate. Street-only walks and cached street paths
//! must be identical for nearby inputs with the same projection.
use super::{Mode, Point, Router, StopLeg, StopPaths};

pub(in crate::itinerary::options) struct Endpoint<'a> {
    pub(in crate::itinerary::options) street: Router<'a>,
    station: Option<Box<Router<'a>>>,
}

impl Endpoint<'_> {
    pub(super) fn at_entrance(&self, stop: u32) -> bool {
        self.station
            .as_ref()
            .is_some_and(|r| r.stops.contains_key(&stop))
    }

    pub(in crate::itinerary::options) fn for_stop(&self, stop: u32) -> &Router<'_> {
        self.station
            .as_deref()
            .filter(|r| r.stops.contains_key(&stop))
            .unwrap_or(&self.street)
    }
}

impl<'a> StopPaths<'a, '_> {
    pub(super) fn finish(
        self,
        point: Point,
        street: Router<'a>,
        mut legs: Vec<StopLeg>,
    ) -> (Endpoint<'a>, Vec<StopLeg>) {
        let station = if self.p.timing.exact_entrances
            && street.mode == Mode::Walk
            && street.origin_split.is_some()
            && !self.p.cancel.is_cancelled()
        {
            self.station_walk(point, &street, &mut legs)
        } else {
            None
        };
        self.station_times(&mut legs, street.mode);
        (Endpoint { street, station }, legs)
    }

    fn station_walk(
        self,
        point: Point,
        street: &Router,
        legs: &mut Vec<StopLeg>,
    ) -> Option<Box<Router<'a>>> {
        let doors = self.layer.entrances_at(point);
        if doors.is_empty() {
            return None;
        }
        let mut station = Box::new(Router::new(
            self.net,
            Mode::Walk,
            self.p.req(),
            street.reverse,
        ));
        station.stop_search(self.stops);
        station.time_limit = street.time_limit;
        for &s in doors {
            if let Ok(vertex) = u32::try_from(self.layer.stop_vertex[s as usize]) {
                station.set_origin_vertex(vertex);
            }
        }
        if station.states.is_empty() {
            return None;
        }
        station.route_station(&self.p.cancel);
        // Keep only the winning station terminals. Preserve milliseconds
        // through comparison and prefer a documented pathway on an exact tie.
        let mut winners = std::mem::take(&mut station.stops);
        let n = legs.len();
        winners.retain(|&stop, &mut secs| {
            let v = self.layer.stop_vertex[stop as usize] as u32;
            let Some(at) = station.state_at_vertex(v) else {
                return false;
            };
            let next = StopLeg {
                stop,
                secs,
                walk: secs,
            };
            if let Ok(i) = legs[..n].binary_search_by_key(&stop, |l| l.stop) {
                if street.state_at_vertex(v).is_some_and(|old| {
                    street.states[old as usize].millis() < station.states[at as usize].millis()
                }) {
                    return false;
                }
                legs[i] = next;
            } else {
                legs.push(next);
            }
            true
        });
        if winners.is_empty() {
            return None;
        }
        if n != legs.len() {
            legs.sort_unstable_by_key(|l| l.stop);
        }
        station.stops = winners;
        Some(station)
    }
}
