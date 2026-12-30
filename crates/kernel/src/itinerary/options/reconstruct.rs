// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Reconstruct only the paths retained by the passenger search.
//! Boundary times include station traversal even where street geometry ends.

use super::{Path, PathLeg, Planner, Point, Shared, StopSearches};
use crate::itinerary::geom::line_length_m;
use crate::itinerary::hops::ride_line;
use crate::itinerary::links::{self, Links};
use crate::itinerary::transit::egress_line;
use crate::itinerary::{access_distance, street_path_line, Leg, RideRef, Trip};
use crate::street::p2p::Router;
use crate::transit::raptor::route_type_mode;
use crate::RouteError;

pub(super) fn build_trip(
    sh: &Shared,
    path: &Path,
    departure: i32,
    stops: &StopSearches,
    destination: Point,
    scratch: &mut Vec<u32>,
) -> Result<Trip, RouteError> {
    let planner = sh.planner.as_ref().expect("transit search");
    let mut legs = Vec::with_capacity(path.legs.len() + 2);
    legs.push(planner.access_leg(path, stops)?);
    let mut fares = sh.calc.map(|_| {
        let mut charges = Vec::with_capacity(legs.capacity());
        charges.push(0);
        charges
    });
    let mut fare = crate::fares::FareState::default();
    let mut paid = 0;
    for step in &path.legs {
        let leg = match *step {
            PathLeg::Walk { from, to, secs } => {
                let mut walk = planner.stop_transfer_leg(from, to, secs);
                if !stops.traces.draw(sh.net, from, to, &mut walk) {
                    planner.route_transfer(&mut walk, from, to, scratch);
                }
                walk
            }
            PathLeg::Ride {
                stay_seated,
                pattern,
                board_pos,
                alight_pos,
                trip,
                board_time,
                alight_time,
                wait,
                expected,
            } => {
                if let Some(calc) = sh.calc.filter(|_| !stay_seated) {
                    fare = calc.board(&fare, pattern as i32, board_time);
                    paid = calc.total(&fare);
                }
                let (pattern, board, alight) =
                    (pattern as usize, board_pos as usize, alight_pos as usize);
                let layer = planner.layer;
                let pat = &layer.patterns[pattern];
                let mode = route_type_mode(pat.route_type)
                    .ok_or_else(|| {
                        RouteError::Invalid(format!(
                            "unsupported GTFS route_type {}",
                            pat.route_type
                        ))
                    })?
                    .map_or("AIR", |mode| mode.name());
                let line = ride_line(sh.net, layer, pattern, board, alight)
                    .map_err(|why| RouteError::Invalid(format!("not supported: {why}")))?;
                Leg {
                    mode: mode.to_owned(),
                    duration: alight_time - board_time,
                    wait,
                    route: pat.route_id.clone(),
                    distance: line_length_m(&line),
                    line,
                    links: Links::default(),
                    ride: Some(RideRef {
                        stay_seated,
                        ..RideRef::new(layer, pattern, board, alight, Some(trip as usize))
                    }),
                    expected_wait: expected,
                }
            }
        };
        legs.push(leg);
        if let Some(charges) = &mut fares {
            charges.push(paid);
        }
    }
    legs.push(planner.egress_leg(path, stops, destination)?);
    let duration = legs.iter().map(|l| l.duration + l.wait).sum();
    Ok(Trip {
        departure,
        duration,
        legs,
        fares: fares.map(|mut charges| {
            charges.push(paid);
            (paid, charges)
        }),
    })
}

impl Planner<'_> {
    fn stop_state(&self, router: &Router, stop: u32) -> Result<u32, RouteError> {
        self.p.cancel.check()?;
        u32::try_from(self.layer.stop_vertex[stop as usize])
            .ok()
            .and_then(|v| router.state_at_vertex(v))
            .ok_or_else(|| RouteError::Invalid("missing street path for selected stop".into()))
    }

    fn access_leg(&self, path: &Path, stops: &StopSearches) -> Result<Leg, RouteError> {
        let access = stops.access.for_stop(path.access_stop);
        let state = self.stop_state(access, path.access_stop)?;
        let line = street_path_line(access, state);
        let links = if self.p.osm_link_ids {
            links::compacted(self.net, &links::path_edges(access, state))
        } else {
            Links::default()
        };
        Ok(Leg {
            mode: self.p.mode.r5_name().to_owned(),
            duration: path.access_secs,
            wait: 0,
            route: String::new(),
            distance: access_distance(&line, access, stops.origin),
            line,
            links: links.with_station(access, state, false),
            ride: None,
            expected_wait: false,
        })
    }

    fn egress_leg(&self, path: &Path, stops: &StopSearches, d: Point) -> Result<Leg, RouteError> {
        let egress = stops.egress.for_stop(path.egress_stop);
        let state = self.stop_state(egress, path.egress_stop)?;
        let (line, edges) = stops
            .egress_split
            .as_ref()
            .and_then(|split| egress_line(egress, state, split, d))
            .ok_or_else(|| RouteError::Invalid("missing selected egress geometry".into()))?;
        let links = if self.p.osm_link_ids {
            links::lists(self.net, edges)
        } else {
            Links::default()
        };
        Ok(Leg {
            mode: self.p.egress_mode.r5_name().to_owned(),
            duration: path.egress_secs,
            wait: 0,
            route: String::new(),
            distance: line_length_m(&line),
            line,
            links: links.with_station(egress, state, true),
            ride: None,
            expected_wait: false,
        })
    }
}
