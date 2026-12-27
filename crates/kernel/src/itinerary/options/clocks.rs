//! Time-only output from the detailed search. One set of street searches
//! and reverse lower bounds serves every clock requested for the pair.
use super::{connected_stops, dispatch, JourneyScan, Point, Shared, ViaOrders};
use crate::options::bounds::Bounds;
use crate::options::search::{Arrival, Search, Step, NONE};
use crate::{Criterion, Mode, Network, RouteError, TransitLayer, TripOptionsParams};

/// One closed interval of service seconds on a single query clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JourneyWindow {
    /// Earliest departure, fixed unless searching by arrival.
    pub start_s: i32,
    /// Latest permitted arrival including egress.
    pub deadline_s: i32,
    /// Select the latest feasible departure in the interval.
    pub arrive_by: bool,
}

/// Times and provenance of a fastest trip without its geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JourneyTime {
    /// Actual selected departure on the query clock.
    pub departure_s: i32,
    /// Arrival including the final street leg.
    pub arrival_s: i32,
    /// Number of boardings, including the first. Zero for a direct trip.
    pub boardings: u32,
    /// Total seconds on foot under the same policy as trip options.
    pub walking_s: i32,
    /// At least one selected event requires accepting estimates.
    pub estimated: bool,
}

/// Query ordered pairs of (latitude, longitude) at multiple service clocks.
/// Output is pair-major then window-major. An absent value means no
/// solution with this timing policy. Like a detailed journey, this uses
/// a deterministic expected wait for unscheduled frequencies when allowed.
///
/// Only the time objective is used. Windows replace the ordinary departure,
/// deadline and minute grid. Each must fit the trip budget and the 48-hour
/// axis. Returns an error for inconsistent dimensions, invalid parameters,
/// fares or cancellation. The caller bounds the number of pairs per batch.
pub fn journey_times(
    network: &Network,
    origins: &[Point],
    destinations: &[Point],
    windows: &[JourneyWindow],
    params: &TripOptionsParams,
) -> Result<Vec<Vec<Option<JourneyTime>>>, RouteError> {
    if windows.is_empty()
        || windows.iter().any(|w| {
            w.start_s < 0
                || w.deadline_s >= 48 * 3600
                || w.deadline_s < w.start_s
                || w.deadline_s - w.start_s > params.max_trip_duration.saturating_mul(60)
        })
    {
        return Err(RouteError::Invalid("invalid journey time windows".into()));
    }
    if params.fare_structure.is_some() || params.max_fare.is_finite() {
        return Err(RouteError::Invalid(
            "journey times do not support fare constraints".into(),
        ));
    }
    let mut p = params.clone();
    p.criteria = vec![Criterion::Time];
    p.time_resolution = 1;
    p.walk_resolution = 1;
    p.time_window = 1;
    p.departure_time = windows[0].start_s;
    p.arrive_by_s = None;
    p.itineraries = false;
    let tuned = if p.transit_modes.is_empty() {
        None
    } else {
        network.at_speed(p.walk_speed)
    };
    dispatch(
        network.street(),
        network.tuned_pair(&tuned),
        origins,
        destinations,
        &p,
        &network.option_cache,
        |sh, _, o, d, scratch, search| clocks(sh, o, d, windows, scratch, search),
    )
}

fn clocks(
    sh: &Shared,
    o: Point,
    d: Point,
    windows: &[JourneyWindow],
    scratch: &mut Vec<u32>,
    search: &mut Search,
) -> Result<Vec<Option<JourneyTime>>, RouteError> {
    if ![o.0, o.1, d.0, d.1].iter().all(|v| v.is_finite()) {
        return Err(RouteError::Invalid("invalid journey endpoint".into()));
    }
    let mut via = ViaOrders::as_stated();
    let limit = sh.ip.direct_limit_s(sh.p.timing.direct_walk_s);
    let direct = super::super::direct_path(sh.net, sh.ip, o, d, scratch, &mut via, limit)
        .map(|path| path.duration)
        .filter(|&t| t <= limit)
        .map(|t| (t, if sh.p.mode == Mode::Walk { t } else { 0 }));
    let street = || {
        windows
            .iter()
            .map(|w| {
                let (duration, walking_s) = direct?;
                let departure_s = if w.arrive_by {
                    w.deadline_s - duration
                } else {
                    w.start_s
                };
                let arrival_s = departure_s + duration;
                (departure_s >= w.start_s && arrival_s <= w.deadline_s).then_some(JourneyTime {
                    departure_s,
                    arrival_s,
                    walking_s,
                    boardings: 0,
                    estimated: false,
                })
            })
            .collect()
    };
    let (Some(planner), Some(sn)) = (&sh.planner, &sh.search_net) else {
        return Ok(street());
    };
    let ss = connected_stops(planner, sn, o, d, scratch, &mut via)?;
    if ss.access_legs.is_empty() || ss.egress_legs.is_empty() {
        return Ok(street());
    }
    let bounds = Bounds::new(sn, &ss.egress_legs);
    let scan = JourneyScan {
        planner,
        sn,
        ss: &ss,
        direct,
        bounds: &bounds,
    };
    search.transfer_times.clear();
    let mut out = Vec::with_capacity(windows.len());
    for w in windows {
        sh.p.cancel.check()?;
        let time = if w.arrive_by {
            scan.latest(search, w.start_s, w.deadline_s)?
        } else {
            scan.fastest(search, w.start_s, w.deadline_s)?
        };
        out.push(time);
    }
    Ok(out)
}

impl JourneyScan<'_> {
    pub(super) fn fastest(
        &self,
        search: &mut Search,
        dep: i32,
        deadline: i32,
    ) -> Result<Option<JourneyTime>, RouteError> {
        let found = self
            .arrivals(search, dep)?
            .into_iter()
            .min_by_key(|a| a.total);
        Ok(found
            .filter(|a| a.total <= deadline - dep)
            .map(|a| JourneyTime {
                departure_s: dep,
                arrival_s: dep + a.total,
                walking_s: a.walk,
                boardings: a.rides,
                estimated: estimated(self.sn.layer, search, a),
            }))
    }
}

/// Read the selected vehicles and exact stop positions before the next
/// timetable probe reuses the label arena.
fn estimated(layer: &TransitLayer, search: &Search, arrival: Arrival) -> bool {
    let mut i = arrival.label;
    while i != NONE {
        let l = search.arena[i as usize];
        if let Step::Ride {
            pattern,
            trip,
            board_pos,
            alight_pos,
            expected,
            ..
        } = l.step
        {
            let vehicle = &layer.patterns[pattern as usize].trips[trip as usize];
            if expected
                || vehicle.trip_id.is_empty()
                || !vehicle.published(board_pos as usize, true)
                || !vehicle.published(alight_pos as usize, false)
            {
                return true;
            }
        }
        i = l.back;
    }
    false
}
