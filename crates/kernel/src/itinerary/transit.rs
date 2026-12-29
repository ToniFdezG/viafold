// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The public transport trip of the ported `TripPlanner` with `fastRaptor`
//! (`shortest_path = TRUE`, no fares): an access stop search, an egress
//! stop search backwards from the destination,
//! `FastRaptorWorker` over the departure window keeping the paths to the
//! egress stops (`searchFastRaptorOrigin`, `addFastRaptorTrip`), the trip
//! read from the best path (`Trip(Path, ...)`), and its legs rebuilt
//! (`Trip.augment`).

use super::geom::{edge_line, line_length_m, Line};
use super::hops::ride_line;
use super::links::{self, Links};
use super::mc::McFares;
use super::{
    access_distance, street_path_line, trip_of_ride, via::ViaOrders, ItineraryParams, Leg, RideRef,
    Trip,
};
use crate::street::link::{find_split, Split};
use crate::street::p2p::{Router, NONE};
use crate::street::stops::StopIndex;
use crate::street::{Mode, StreetNetwork};
use crate::transit::matrix::weekday;
use crate::transit::matrix::TransitData;
use crate::transit::raptor::{
    self, route_type_mode, Filtered, PathArena, RaptorRequest, UNREACHED,
};
use crate::{RouteError, TransitLayer};

/// The two public itinerary entry points share access and geometry.
pub(super) enum Adapter {
    Scheduled,
    Passenger,
}

/// What every pair of a call shares.
pub(crate) struct Planner<'a> {
    pub(super) net: &'a StreetNetwork,
    pub(super) layer: &'a TransitLayer,
    pub(super) data: &'a TransitData,
    pub(super) p: &'a ItineraryParams,
    filtered: Option<Filtered>,
    /// Reverse lookup over the linked stop vertices.
    pub(super) vertex_stop: StopIndex,
    /// McRAPTOR's patterns (running on the date, of the modes asked for)
    /// and services running on the date.
    pub(super) mc_allowed: Vec<bool>,
    pub(super) mc_active: Vec<bool>,
    /// McRAPTOR's timetables of those patterns, made by the first search
    /// that needs them.
    pub(super) mc_schedules: std::sync::OnceLock<crate::transit::mcraptor::Schedules>,
    /// With a fare structure, the calculator and `request.maxFare`.
    pub(super) fares: Option<McFares<'a>>,
}

/// R5's `TransitLayer.TRANSFER_DISTANCE_LIMIT_METERS`.
const TRANSFER_DISTANCE_LIMIT_M: i32 = 1000;

pub(super) fn stop_index(layer: &TransitLayer) -> StopIndex {
    StopIndex::new(&layer.stop_vertex, |s| {
        !layer.mapped_station(s) || !layer.patterns_for_stop[s].is_empty()
    })
}

impl<'a> Planner<'a> {
    pub(super) fn new(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        p: &'a ItineraryParams,
        calc: Option<&'a crate::fares::FareCalculator>,
        adapter: Adapter,
    ) -> Result<Self, RouteError> {
        let active = layer.active_services(p.date, weekday(p.date));
        let mc_allowed = layer
            .allowed_patterns(&active, &p.transit_modes, p.routes.as_ref())
            .map_err(RouteError::Invalid)?;
        let filtered = match adapter {
            Adapter::Passenger => None,
            Adapter::Scheduled if p.shortest_path && calc.is_none() => {
                Some(Filtered::new(layer, &active, &mc_allowed).map_err(RouteError::Invalid)?)
            }
            Adapter::Scheduled => {
                // McRAPTOR builds its own schedules lazily. Preserve validation
                // even if the request has no pairs or reaches no stops.
                raptor::check_mc_timetable(layer, &active, &mc_allowed)
                    .map_err(RouteError::Invalid)?;
                None
            }
        };
        let vertex_stop = stop_index(layer);
        let fares = calc.map(|calc| McFares {
            calc,
            max_fare: crate::transit::matrix::max_fare_cents(p.max_fare),
        });
        Ok(Planner {
            net,
            layer,
            data,
            p,
            filtered,
            vertex_stop,
            mc_allowed,
            mc_active: active,
            mc_schedules: std::sync::OnceLock::new(),
            fares,
        })
    }

    pub(super) fn uses_range_raptor(&self) -> bool {
        self.filtered.is_some()
    }

    /// The fastest public transport trip from `o` to `d`, already
    /// augmented, or `None`.
    pub(crate) fn fastest_trip(
        &self,
        o: (f64, f64),
        d: (f64, f64),
        scratch: &mut Vec<u32>,
        via: &mut ViaOrders,
    ) -> Result<Option<Trip>, RouteError> {
        let (net, p, layer) = (self.net, self.p, self.layer);
        let max_t = p.max_trip_duration * 60;
        // egress: the stops reached backwards from the destination
        let mut egress = Router::new(net, p.egress_mode, p.req(), true);
        egress.stop_search(&self.vertex_stop);
        egress.time_limit = p.stop_search_limit(p.egress_mode);
        via.prepare(&mut egress);
        let Some(ds) = find_split(net, d.0, d.1, p.egress_mode, scratch) else {
            return Ok(None);
        };
        if !egress.set_egress_origin(ds) {
            return Ok(None);
        }
        egress.route(&p.cancel);
        via.collect(&mut egress);
        if let Some(why) = egress.unsupported {
            return Err(RouteError::Invalid(format!("not supported: {why}")));
        }
        let mut egress_times: Vec<(u32, i32)> = egress
            .reached_stops()
            .iter()
            .filter(|(_, &t)| t < max_t)
            .map(|(&s, &t)| (s, t))
            .collect();
        egress_times.sort_unstable();
        if egress_times.is_empty() {
            return Ok(None);
        }
        // access
        let mut access = Router::new(net, p.mode, p.req(), false);
        access.stop_search(&self.vertex_stop);
        access.time_limit = p.stop_search_limit(p.mode);
        via.prepare(&mut access);
        let Some(os) = find_split(net, o.0, o.1, p.mode, scratch) else {
            return Ok(None);
        };
        access.set_origin_split(os);
        access.route(&p.cancel);
        via.collect(&mut access);
        let mut access_times: Vec<(u32, i32)> = access
            .reached_stops()
            .iter()
            .filter(|(_, &t)| t < max_t)
            .map(|(&s, &t)| (s, t))
            .collect();
        access_times.sort_unstable();
        if access_times.is_empty() {
            return Ok(None);
        }
        // the test switch fails in addFastRaptorTrip, once an origin
        // search exists
        if p.fail_fast_raptor {
            return Err(fallback("fail_fast_raptor is set"));
        }
        // FastRaptorWorker over the window, paths kept to the egress stops
        let n_stops = layer.stop_ids.len();
        let mut retain = vec![false; n_stops];
        for &(s, _) in &egress_times {
            retain[s as usize] = true;
        }
        let req = RaptorRequest {
            from_time: p.departure_time,
            time_window: p.time_window,
            max_rides: p.max_rides,
            max_duration: max_t,
            walk_mms: (p.req().walk * 1000.0f32) as i32,
            max_walk_min: p.max_walk_time,
            monte_carlo_draws: p.time_window,
            seed: None,
            origin: o,
        };
        let mut times = Vec::new();
        let mut arena = PathArena::default();
        raptor::route_paths_into(
            layer,
            &self.data.transfers,
            self.filtered
                .as_ref()
                .expect("RAPTOR index for fastest trip"),
            &access_times,
            &req,
            &retain,
            &p.cancel,
            &mut times,
            &mut arena,
        );
        p.cancel.check()?;
        let n_iter = times.len() / n_stops.max(1);
        // best departure per stop: least travel time, ties to the earliest
        let mut tt = vec![UNREACHED; n_stops];
        let mut dep = vec![0i32; n_stops];
        let mut path = vec![NONE; n_stops];
        for i in 0..n_iter {
            let departure = p.departure_time + (p.time_window - 1 - i as i32) * 60;
            for &(s, _) in &egress_times {
                let s = s as usize;
                let time = times[i * n_stops + s];
                let Some(k) = arena.index(i, s) else { continue };
                if time == UNREACHED {
                    continue;
                }
                if time < tt[s] || (time == tt[s] && departure < dep[s]) {
                    tt[s] = time;
                    dep[s] = departure;
                    path[s] = k;
                }
            }
        }
        let mut best: Option<(usize, i32)> = None;
        for &(s, e) in &egress_times {
            let s = s as usize;
            if path[s] == NONE {
                continue;
            }
            let total = tt[s] + e;
            let better = match best {
                None => true,
                Some((b, bt)) => total < bt || (total == bt && dep[s] < dep[b]),
            };
            if better {
                best = Some((s, total));
            }
        }
        let Some((stop, total)) = best else {
            return Ok(None);
        };
        let egress_s = egress_times
            .iter()
            .find(|&&(s, _)| s as usize == stop)
            .expect("an egress stop")
            .1;
        let access_of = |s: u32| {
            access_times
                .binary_search_by_key(&s, |&(k, _)| k)
                .ok()
                .map(|i| access_times[i].1)
        };
        // Trip(Path, departure, accessTimes, egressSeconds, expectedTotal)
        let legs = arena.legs(path[stop]);
        let departure = dep[stop];
        let Some(first_access) = legs.first().and_then(|l| access_of(l.board_stop)) else {
            return Err(fallback("its path does not start at an access stop"));
        };
        let mut ready = departure + first_access;
        let mut out: Vec<Leg> = Vec::new();
        let mut rides: Vec<(usize, u32, u32)> = Vec::new(); // (index in out, from stop, to stop) for walks
        for (k, l) in legs.iter().enumerate() {
            if k > 0 && !l.stay_seated {
                let prev_alight = legs[k - 1].alight_stop;
                if prev_alight != l.board_stop {
                    rides.push((out.len(), prev_alight, l.board_stop));
                    out.push(self.stop_transfer_leg(prev_alight, l.board_stop, l.transfer_time));
                    ready += l.transfer_time;
                }
            }
            let wait = l.board_time - ready;
            if wait < 0 {
                return Err(fallback("its path boards before reaching the stop"));
            }
            let pattern = l.pattern as usize;
            let (from_pos, to_pos, trip) = if let Some((t, from, to)) = l.linked {
                (from as usize, to as usize, Some(t as usize))
            } else {
                let (from_pos, to_pos) = stop_positions(
                    layer,
                    pattern,
                    l.board_stop,
                    l.alight_stop,
                    l.board_time,
                    l.ride_time,
                )
                .ok_or_else(|| fallback("its ride stops are not in its pattern"))?;
                // the vehicle: a trip running on the date with the ride's times
                // at those positions (none when the positions are only the
                // shortest span between the two stops)
                let trip = trip_of_ride(
                    layer,
                    &self.mc_active,
                    pattern,
                    (from_pos, to_pos),
                    (l.board_time, l.board_time + l.ride_time),
                    false,
                );
                (from_pos, to_pos, trip)
            };
            let pat = &layer.patterns[pattern];
            let mode = match route_type_mode(pat.route_type) {
                Some(Some(m)) => m.name().to_string(),
                _ => return Err(fallback("a route type without a transit mode")),
            };
            let line = ride_line(net, layer, pattern, from_pos, to_pos)
                .map_err(|why| RouteError::Invalid(format!("not supported: {why}")))?;
            let distance = line_length_m(&line);
            out.push(Leg {
                mode,
                duration: l.ride_time,
                wait,
                route: pat.route_id.clone(),
                line,
                distance,
                links: Links::default(),
                ride: Some(RideRef {
                    stay_seated: l.stay_seated,
                    ..RideRef::new(layer, pattern, from_pos, to_pos, trip)
                }),
                expected_wait: false,
            });
            ready = l.board_time + l.ride_time;
        }
        if ready - departure + egress_s != total {
            return Err(fallback("its path duration does not match its travel time"));
        }
        let n_legs = out.len();
        // Trip.augment: access and egress legs, walks between stops on the
        // streets
        for (i, from, to) in rides {
            self.route_transfer(&mut out[i], from, to, scratch);
        }
        let first_board = legs[0].board_stop;
        let v = layer.stop_vertex[first_board as usize];
        if let Some(st) = (v >= 0).then(|| access.state_at_vertex(v as u32)).flatten() {
            let line = street_path_line(&access, st);
            let distance = access_distance(&line, &access, o);
            let links = if p.osm_link_ids {
                links::compacted(net, &links::path_edges(&access, st))
            } else {
                Links::default()
            };
            out.insert(
                0,
                Leg {
                    mode: p.mode.r5_name().to_string(),
                    duration: access.states[st as usize].dur,
                    wait: 0,
                    route: String::new(),
                    line,
                    distance,
                    links: links.with_station(&access, st, false),
                    ride: None,
                    expected_wait: false,
                },
            );
        }
        let last_alight = legs[legs.len() - 1].alight_stop;
        let v = layer.stop_vertex[last_alight as usize];
        if let Some(st) = (v >= 0).then(|| egress.state_at_vertex(v as u32)).flatten() {
            match egress_line(&egress, st, &ds, d) {
                Some((line, edges)) => {
                    let distance = line_length_m(&line);
                    let links = if p.osm_link_ids {
                        links::lists(net, edges)
                    } else {
                        Links::default()
                    };
                    out.push(Leg {
                        mode: p.egress_mode.r5_name().to_string(),
                        duration: egress.states[st as usize].dur,
                        wait: 0,
                        route: String::new(),
                        line,
                        distance,
                        links: links.with_station(&egress, st, true),
                        ride: None,
                        expected_wait: false,
                    });
                }
                // EgressPath.InvalidOriginException: the trip is skipped
                None => return Ok(None),
            }
        }
        let duration = out.iter().map(|l| l.duration + l.wait).sum();
        Ok(Some(Trip {
            direct: false,
            departure,
            sort_duration: total,
            sort_legs: n_legs,
            duration,
            legs: out,
            fares: None,
        }))
    }

    /// `Trip.newStopTransferLeg`: a walk between two stops as a straight
    /// line between their vertices (empty when either is unlinked or they
    /// are the same stop), `(int)` its planar length as its distance.
    pub(super) fn stop_transfer_leg(&self, from: u32, to: u32, duration: i32) -> Leg {
        let (net, layer) = (self.net, self.layer);
        let (a, b) = (
            layer.stop_vertex[from as usize],
            layer.stop_vertex[to as usize],
        );
        let line: Line = if from != to && a >= 0 && b >= 0 {
            let pt = |v: i32| {
                let v = v as usize;
                [f64::from(net.v_lon[v]) / 1e7, f64::from(net.v_lat[v]) / 1e7]
            };
            vec![pt(a), pt(b)]
        } else {
            Vec::new()
        };
        let planar = match line.as_slice() {
            [p, q] => ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt(),
            _ => 0.0,
        };
        Leg {
            mode: Mode::Walk.r5_name().to_string(),
            duration,
            wait: 0,
            route: String::new(),
            line,
            distance: planar as i32,
            links: Links::default(),
            ride: None,
            expected_wait: false,
        }
    }

    /// `TripLeg.augmentTransitLeg` for a walk between stops: routed again
    /// on foot, at most 1 km, toward the second stop's coordinates; the
    /// path replaces the line and gives the distance, the duration stays
    /// RAPTOR's.
    pub(super) fn route_transfer(&self, leg: &mut Leg, from: u32, to: u32, scratch: &mut Vec<u32>) {
        if self.p.walk_intersections
            || self.p.stairs_time_factor != 1.0
            || self.data.transfers.fractional_from(from)
            || self.layer.mapped_station(from as usize)
            || self.layer.mapped_station(to as usize)
        {
            if let Some((r, last)) = self.transfer_path(from, to) {
                leg.line = street_path_line(&r, last);
                leg.distance = line_length_m(&leg.line);
                if self.p.osm_link_ids {
                    leg.links = links::compacted(self.net, &links::path_edges(&r, last));
                }
                leg.links = std::mem::take(&mut leg.links).with_station(&r, last, false);
            } else {
                leg.line.clear();
                leg.distance = 0;
            }
            return;
        }
        let (net, layer, p) = (self.net, self.layer, self.p);
        let (a, b) = (
            layer.stop_vertex[from as usize],
            layer.stop_vertex[to as usize],
        );
        if a < 0 || b < 0 {
            return;
        }
        let mut r = Router::new(net, Mode::Walk, p.req(), false);
        r.distance_limit_m = TRANSFER_DISTANCE_LIMIT_M;
        r.set_origin_vertex(a as u32);
        let (lat, lon) = (
            f64::from(net.v_lat[b as usize]) / 1e7,
            f64::from(net.v_lon[b as usize]) / 1e7,
        );
        let dest = find_split(net, lat, lon, Mode::Walk, scratch);
        if let Some(ds) = dest {
            r.set_destination(ds);
        }
        r.route(&p.cancel);
        let Some(ds) = dest else { return };
        let Some(last) = r.final_state(&ds) else {
            return;
        };
        leg.line = street_path_line(&r, last);
        leg.distance = line_length_m(&leg.line);
        if p.osm_link_ids {
            leg.links = links::compacted(net, &links::path_edges(&r, last));
        }
    }
    /// Use the linked stop vertices in both timing and geometry.
    pub(super) fn transfer_path(&self, from: u32, to: u32) -> Option<(Router<'_>, u32)> {
        let a = u32::try_from(self.layer.stop_vertex[from as usize]).ok()?;
        let b = u32::try_from(self.layer.stop_vertex[to as usize]).ok()?;
        let mut r = Router::new(self.net, Mode::Walk, self.p.req(), false);
        r.distance_limit_m = TRANSFER_DISTANCE_LIMIT_M;
        r.set_origin_vertex(a);
        r.target_vertex = Some(b);
        r.route(&self.p.cancel);
        let last = r.state_at_vertex(b)?;
        Some((r, last))
    }
}

/// The error for a pair routed with McRAPTOR after FastRaptor fails.
pub(super) fn fallback(why: &str) -> RouteError {
    RouteError::Invalid(format!("{FALLBACK}({why})"))
}

const FALLBACK: &str =
    "not supported: this trip is routed with the multi-criteria router because the fastest-trip \
     router's path fails ";

/// Whether `e` is [`fallback`]'s.
pub(super) fn is_fallback(e: &RouteError) -> bool {
    matches!(e, RouteError::Invalid(m) if m.starts_with(FALLBACK))
}

/// `Trip.stopPositions`: the positions in the pattern of a ride's board
/// and alight stops whose schedule matches the ride, else the shortest
/// span.
fn stop_positions(
    layer: &TransitLayer,
    pattern: usize,
    board: u32,
    alight: u32,
    board_time: i32,
    ride_time: i32,
) -> Option<(usize, usize)> {
    let pat = &layer.patterns[pattern];
    let mut best: Option<(usize, usize)> = None;
    for pp in 0..pat.stops.len() {
        if pat.stops[pp] != board {
            continue;
        }
        for q in pp + 1..pat.stops.len() {
            if pat.stops[q] != alight {
                continue;
            }
            for trip in &pat.trips {
                if trip.departures()[pp] == board_time
                    && trip.arrivals()[q] == board_time + ride_time
                {
                    return Some((pp, q));
                }
            }
            if best.is_none_or(|(a, b)| q - pp < b - a) {
                best = Some((pp, q));
            }
        }
    }
    best
}

/// Check the destination seed without decoding any geometry. A selected
/// journey can draw the line using exactly the same state chain later.
pub(super) fn valid_egress(r: &Router, st: u32, split: &Split) -> bool {
    trace_egress(r, st, split, |_| {}).is_some()
}

enum WalkEnd {
    Entrance,
    Street { from_zero: bool },
}

/// Visit full edges from stop to destination. Only street seeds need a
/// final partial edge from one end of the destination split.
fn trace_egress(
    r: &Router,
    mut state: u32,
    split: &Split,
    mut visit: impl FnMut(u32),
) -> Option<WalkEnd> {
    let seed = loop {
        let s = &r.states[state as usize];
        if s.back == NONE {
            break s;
        }
        visit(s.back_edge as u32);
        state = s.back;
    };
    if seed.back_edge == -1 && r.is_station_walk() {
        Some(WalkEnd::Entrance)
    } else if seed.back_edge == split.edge as i32 && seed.vertex == split.vertex0 {
        Some(WalkEnd::Street { from_zero: true })
    } else if seed.back_edge == split.edge as i32 + 1 && seed.vertex == split.vertex1 {
        Some(WalkEnd::Street { from_zero: false })
    } else {
        None
    }
}

/// `EgressPath.build`: the edges from the stop's state back to the
/// seed at the destination's split, the part of the split edge up to the
/// split point, and the destination itself; consecutive equal points
/// once. With the line, the edges of its `streetEdges` (the partial edge
/// when it has a length). `None` when the path does not end at a seed
/// (R5's `InvalidOriginException`).
pub(super) fn egress_line(
    r: &Router,
    st: u32,
    split: &Split,
    d: (f64, f64),
) -> Option<(Line, Vec<u32>)> {
    let mut line: Line = Vec::new();
    let mut edges = Vec::new();
    let append = |line: &mut Line, pts: &[[f64; 2]]| {
        for &p in pts {
            if line.last() != Some(&p) {
                line.push(p);
            }
        }
    };
    let end = trace_egress(r, st, split, |edge| {
        append(&mut line, &edge_line(r.net, edge as usize));
        edges.push(edge);
    })?;
    let WalkEnd::Street { from_zero: from0 } = end else {
        return Some((line, edges));
    };
    let full = edge_line(r.net, split.edge as usize);
    let seg = split.seg as usize;
    let mut partial: Line = if from0 {
        full[..=seg].to_vec()
    } else {
        full[seg + 1..].iter().rev().copied().collect()
    };
    partial.push([
        f64::from(split.fixed_lon) / 1e7,
        f64::from(split.fixed_lat) / 1e7,
    ]);
    if partial.len() == 1 {
        partial.push(partial[0]);
    }
    append(&mut line, &partial);
    let split = r.cost_split(*split);
    let partial_mm = if from0 {
        split.distance0_mm
    } else {
        split.distance1_mm
    };
    if partial_mm > 0 {
        edges.push(if from0 { split.edge } else { split.edge + 1 });
    }
    append(&mut line, &[[d.1, d.0]]);
    if line.len() == 1 {
        line.push(line[0]);
    }
    Some((line, edges))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egress_screen_and_geometry_agree_on_valid_and_unrelated_seeds() {
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let net = graph.street();
        let d = (38.905, -77.0405);
        let split = find_split(net, d.0, d.1, Mode::Walk, &mut Vec::new()).unwrap();
        let other = find_split(net, 38.909, -77.03, Mode::Walk, &mut Vec::new()).unwrap();
        assert_ne!(split.edge, other.edge);
        let mut r = Router::new(net, Mode::Walk, ItineraryParams::default().req(), true);
        r.time_limit = 300;
        assert!(r.set_egress_origin(split));
        r.route(&crate::CancelToken::new());
        assert!(r.states.len() > 2);
        for id in 0..r.states.len() as u32 {
            for (end, expected) in [(split, true), (other, false)] {
                assert_eq!(valid_egress(&r, id, &end), expected);
                assert_eq!(egress_line(&r, id, &end, d).is_some(), expected);
            }
        }
    }
}
