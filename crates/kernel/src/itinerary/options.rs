// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The pairs of [`trip_options`](crate::trip_options): the street searches
//! of the trip planner (direct trip, access and egress stop searches,
//! reused from `transit` and `mc`), Viafold's multi-criteria search
//! (`crate::options::search`) at every departure minute, the merge of the
//! minutes into options, and their legs built as `detailed_itineraries()`
//! builds them (`Planner::augment`).

mod clocks;
mod endpoints;
mod frequency;
use super::geom::minutes_1dp;
use super::mc::{RawLeg, RawTrip};
use super::transfer_paths::TransferPaths;
use super::transit::{Adapter, Planner};
use super::via::ViaOrders;
use super::{direct_trip, ItineraryParams, Trip};
use crate::fares::incremental::FareModel;
use crate::fares::FareCalculator;
use crate::options::search::{self, Arrival, Search, Step, StopLeg, NONE};
use crate::options::{Criteria, TripOption, TripOptionsParams};
use crate::street::link::Split;
use crate::street::p2p::Router;
use crate::street::{Mode, StreetNetwork};
use crate::transit::matrix::TransitData;
use crate::transit::raptor::route_type_mode;
use crate::{RouteError, TransitLayer};
pub use clocks::{
    journey_durations, journey_series, journey_times, journey_traces, JourneyDuration,
    JourneyOutcome, JourneyRide, JourneyTime, JourneyTrace, JourneyWindow,
};
use endpoints::StopPaths;
pub use endpoints::{stop_walks, StopWalk, StopWalkParams, StopWalks};
pub use frequency::{
    frequency_assignment, ExpectedTime, FrequencyDemand, FrequencyResult, FrequencyRide,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One leg between stops of a trip found by the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PathLeg {
    Ride {
        stay_seated: bool,
        trip: u32,
        pattern: u32,
        board_pos: u32,
        alight_pos: u32,
        board_time: i32,
        alight_time: i32,
        /// Seconds between reaching the stop and boarding.
        wait: i32,
        /// `board_time` is an expected time (a frequency-based vehicle
        /// without `exact_times`), so `wait` is an expected wait.
        expected: bool,
    },
    Walk {
        from: u32,
        to: u32,
        secs: i32,
    },
}

/// A trip found by the search, read off its labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Path {
    pub(crate) access_stop: u32,
    pub(crate) access_secs: i32,
    pub(crate) legs: Vec<PathLeg>,
    pub(crate) egress_stop: u32,
    pub(crate) egress_secs: i32,
}

/// Read the trip behind `a` from the search's labels.
pub(crate) fn path_of(s: &Search, a: &Arrival, egress: &[StopLeg], departure: i32) -> Path {
    let mut legs = Vec::new();
    let mut k = a.label;
    let mut first = a.label;
    while k != NONE {
        let l = s.arena[k as usize];
        match l.step {
            Step::Access => first = k,
            Step::Ride {
                trip,
                pattern,
                board_pos,
                alight_pos,
                board_time,
                expected,
            } => {
                let before = s.arena[l.back as usize].time;
                legs.push(PathLeg::Ride {
                    stay_seated: l.stay_seated(&s.arena),
                    trip,
                    pattern,
                    board_pos,
                    alight_pos,
                    board_time,
                    alight_time: l.time,
                    wait: board_time - before,
                    expected,
                });
            }
            Step::Transfer => {
                let b = s.arena[l.back as usize];
                legs.push(PathLeg::Walk {
                    from: b.stop,
                    to: l.stop,
                    secs: l.time - b.time,
                });
            }
        }
        k = l.back;
    }
    legs.reverse();
    let f = s.arena[first as usize];
    let e = egress[a.egress as usize];
    Path {
        access_stop: f.stop,
        access_secs: f.time - departure,
        legs,
        egress_stop: e.stop,
        egress_secs: e.secs,
    }
}

impl Path {
    /// `(pattern, board time)` of the rides.
    pub(crate) fn rides(&self) -> Vec<(i32, i32)> {
        self.legs
            .iter()
            .filter_map(|l| match l {
                PathLeg::Ride {
                    stay_seated: false,
                    pattern,
                    board_time,
                    ..
                } => Some((*pattern as i32, *board_time)),
                PathLeg::Walk { .. }
                | PathLeg::Ride {
                    stay_seated: true, ..
                } => None,
            })
            .collect()
    }
}

/// What makes two trips of different minutes the same option, besides
/// their values: the street modes, and the route and stops of each ride.
fn signature(layer: Option<&TransitLayer>, p: &TripOptionsParams, path: Option<&Path>) -> Vec<u32> {
    let code = |m: Mode| m as u32;
    match path {
        None => vec![0, code(p.mode)],
        Some(path) => {
            let layer = layer.expect("transit");
            let mut v = vec![1, code(p.mode), code(p.egress_mode)];
            for l in &path.legs {
                if let PathLeg::Ride {
                    pattern,
                    board_pos,
                    alight_pos,
                    ..
                } = *l
                {
                    let pat = &layer.patterns[pattern as usize];
                    v.extend([
                        layer.pattern_route[pattern as usize],
                        pat.stops[board_pos as usize],
                        pat.stops[alight_pos as usize],
                    ]);
                }
            }
            v
        }
    }
}

/// `WALK > BUS 343 > WALK`.
fn description(layer: Option<&TransitLayer>, p: &TripOptionsParams, path: Option<&Path>) -> String {
    let Some(path) = path else {
        return p.mode.r5_name().to_string();
    };
    let layer = layer.expect("transit");
    let mut parts = vec![p.mode.r5_name().to_string()];
    for l in &path.legs {
        if let PathLeg::Ride { pattern, .. } = *l {
            let pat = &layer.patterns[pattern as usize];
            let mode = match route_type_mode(pat.route_type) {
                Some(Some(m)) => m.name(),
                _ => "AIR",
            };
            let r = &layer.routes[layer.pattern_route[pattern as usize] as usize];
            let name = r
                .short_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&r.route_id);
            parts.push(format!("{mode} {name}"));
        }
    }
    parts.push(p.egress_mode.r5_name().to_string());
    parts.join(" > ")
}

/// The values of an option: total seconds, fare cents (-1 without a fare
/// structure), transfers, seconds on foot.
type Values = (i32, i32, u32, i32);

/// An option being merged over the minutes.
struct Merged {
    /// At the representative minute.
    values: Values,
    /// The representative minute: the least total time, the earliest of
    /// equal ones.
    departure: i32,
    departures: Vec<i32>,
    totals: Vec<i32>,
    /// The trip at the representative minute (`None`: the direct trip).
    path: Option<Path>,
    description: String,
}

/// Per-network state. A street scenario bypasses the endpoint store.
#[derive(Clone, Default)]
pub(crate) struct Cache {
    index: search::Cache,
    walks: endpoints::Walks,
    grid: clocks::Recent,
}

/// What every pair of a call shares.
struct Shared<'a> {
    walks: Option<&'a endpoints::Walks>,
    grid: Option<&'a clocks::Recent>,
    net: &'a StreetNetwork,
    layer: Option<&'a TransitLayer>,
    planner: Option<Planner<'a>>,
    search_net: Option<search::Network<'a>>,
    calc: Option<&'a FareCalculator>,
    ip: &'a ItineraryParams,
    p: &'a TripOptionsParams,
}

pub(crate) fn trip_options_impl(
    net: &StreetNetwork,
    transit: Option<(&TransitLayer, &TransitData)>,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    p: &TripOptionsParams,
    cache: &Cache,
) -> Result<Vec<Vec<TripOption>>, RouteError> {
    dispatch(
        net,
        transit,
        Work::Pairs(origins.len(), destinations.len()),
        p,
        cache,
        |sh| {
            workers(sh, origins.len(), |i, worker| {
                plan_pair(sh, i, origins[i], destinations[i], worker)
            })
        },
    )
}

type Point = (f64, f64);

/// Owned by one worker for one dispatch. Endpoints are valid only under
/// its shared graph, timetable, speed, transfer policy and street modes.
#[derive(Default)]
struct Worker {
    splits: Vec<u32>,
    search: Search,
    endpoints: clocks::Endpoints,
}

/// Only paired clock searches need reverse lower bounds. A stationary
/// service study has its own destination strategies and sparse demand.
enum Work {
    Pairs(usize, usize),
    Frequency,
}

fn dispatch<R>(
    net: &StreetNetwork,
    transit: Option<(&TransitLayer, &TransitData)>,
    work: Work,
    p: &TripOptionsParams,
    cache: &Cache,
    run: impl FnOnce(&Shared) -> Result<R, RouteError>,
) -> Result<R, RouteError> {
    if let Some(end) = p.arrive_by_s {
        p.require_fixed_clocks()?;
        if p.time_window != 1
            || end < p.departure_time
            || end >= 48 * 3600
            || end.saturating_sub(p.departure_time) > p.max_trip_duration.saturating_mul(60)
            || p.fare_structure.is_some()
        {
            return Err(RouteError::Invalid(
                "deadline requires a single FIFO search within one trip budget and no fare model"
                    .into(),
            ));
        }
    }
    let ip = itinerary_params(p);
    ip.check().map_err(RouteError::Invalid)?;
    if matches!(p.sampling, crate::DepartureSampling::Origin { .. }) {
        crate::transit::sampling::check(p.time_window * 60, p.time_window)?;
    }
    let criteria = Criteria::of(&p.resolved_criteria()?);
    if p.time_resolution < 1 {
        return Err(RouteError::Invalid(
            "time_resolution must be positive".into(),
        ));
    }
    if p.walk_resolution < 1 {
        return Err(RouteError::Invalid(format!(
            "walk_resolution must be at least 1 second, got {}",
            p.walk_resolution
        )));
    }
    if let Work::Pairs(origins, destinations) = work {
        if origins != destinations {
            return Err(RouteError::Invalid(format!(
                "origins and destinations must pair up: {origins} origins, {destinations} destinations"
            )));
        }
    }
    let calc = match (&p.fare_structure, transit) {
        (Some(fs), Some((layer, _))) => Some(FareCalculator::new(fs, layer)?),
        (Some(fs), None) => {
            fs.validate()?;
            None
        }
        _ => None,
    };
    let by_car = p.mode == Mode::Car || (!p.transit_modes.is_empty() && p.egress_mode == Mode::Car);
    let scen = crate::street::scenario::scenario_network(net, &p.scenario, by_car)?;
    let net = scen.as_ref().unwrap_or(net);
    let mut shared = Shared {
        walks: scen.is_none().then_some(&cache.walks),
        grid: scen.is_none().then_some(&cache.grid),
        net,
        layer: None,
        planner: None,
        search_net: None,
        calc: calc.as_ref(),
        ip: &ip,
        p,
    };
    if !p.transit_modes.is_empty() {
        let Some((layer, data)) = transit else {
            return Err(RouteError::Invalid(
                "public transport options need the network's transit layer".into(),
            ));
        };
        let planner = Planner::new(net, layer, data, &ip, calc.as_ref(), Adapter::Passenger)?;
        let track_fare = criteria.fare || p.max_fare.is_finite();
        let fare = match (&calc, track_fare) {
            (Some(c), true) => Some(FareModel::new(c)),
            _ => None,
        };
        let walk_mms = (ip.req().walk * 1000.0f32) as i32;
        let cfg = search::Config {
            timing: p.timing,
            max_rides: p.max_rides,
            max_t: p.max_trip_duration.saturating_mul(60),
            walk_mms: walk_mms.max(1),
            max_transfer_mm: walk_mms.saturating_mul(p.max_walk_time.saturating_mul(60)),
            criteria,
            max_fare: if p.max_fare.is_finite() {
                crate::transit::matrix::max_fare_cents(p.max_fare)
            } else {
                i32::MAX
            },
        };
        let sn = match work {
            Work::Pairs(..) => search::Network::new(
                layer,
                &data.transfers,
                &planner.mc_allowed,
                &planner.mc_active,
                fare,
                cfg,
                &cache.index,
            ),
            Work::Frequency => search::Network::for_rates(
                layer,
                &data.transfers,
                &planner.mc_allowed,
                &planner.mc_active,
                cfg,
                &cache.index,
            ),
        }
        .map_err(RouteError::Invalid)?;
        shared.search_net = Some(sn);
        shared.layer = Some(layer);
        shared.planner = Some(planner);
    }
    run(&shared)
}

fn workers<R: Send>(
    shared: &Shared,
    n: usize,
    compute: impl Fn(usize, &mut Worker) -> Result<R, RouteError> + Sync,
) -> Result<Vec<R>, RouteError> {
    let p = shared.p;
    let next = AtomicUsize::new(0);
    let threads = crate::street::router::worker_threads(p.n_threads, n);
    let cancel = &p.cancel;
    type Chunk<R> = Result<Vec<(usize, R)>, RouteError>;
    let chunks: Vec<Chunk<R>> = crate::sys::scoped(0..threads, |_| {
        let mut out = Vec::new();
        let mut worker = Worker::default();
        while !cancel.is_cancelled() {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                break;
            }
            let v = compute(i, &mut worker)?;
            out.push((i, v));
        }
        Ok(out)
    });
    cancel.check()?;
    let mut slots: Vec<Option<R>> = (0..n).map(|_| None).collect();
    for chunk in chunks {
        for (i, v) in chunk? {
            slots[i] = Some(v);
        }
    }
    Ok(slots
        .into_iter()
        .map(|s| s.expect("every pair is planned"))
        .collect())
}

/// Detailed passenger itineraries for networks with mandatory change
/// rules or frequency service. Keep the vehicle identity while routing
/// so a later feasible inbound survives an earlier prohibited one.
/// Departure minutes are deterministic. Only frequency rides are
/// marked as estimates.
///
/// With `shortest_path`, the fastest trip of the pair over the departure
/// minutes of the window (the first option on total time alone; within
/// `max_fare` with a fare structure). Without it, the alternatives: the
/// fastest trip of each departure minute (with a fare structure, the trips
/// of each minute not dominated on time and fare), one per sequence of
/// routes (the fastest of each), after the trip by the street mode alone
/// (as a call without public transport gives it), in the order of the
/// alternatives of a scheduled network (then by legs and duration).
/// `suboptimal_minutes` above 0 is refused: the search keeps no trips
/// slower than the best.
pub(super) fn passenger_itineraries(
    net: &StreetNetwork,
    transit: (&TransitLayer, &TransitData),
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    p: &ItineraryParams,
    cache: &Cache,
) -> Result<Vec<Vec<super::Itinerary>>, RouteError> {
    use crate::options::Criterion;
    if p.suboptimal_minutes > 0 {
        let reason = if transit.0.has_frequencies {
            "frequency-based trips"
        } else {
            "transfer minima or prohibitions"
        };
        return Err(RouteError::Invalid(format!(
            "suboptimal_minutes must be 0 on a network with {reason}, got {}",
            p.suboptimal_minutes
        )));
    }
    let tp = TripOptionsParams {
        mode: p.mode,
        transit_modes: p.transit_modes.clone(),
        routes: p.routes.clone(),
        egress_mode: p.egress_mode,
        date: p.date,
        departure_time: p.departure_time,
        time_window: p.time_window,
        criteria: if !p.shortest_path && p.fare_structure.is_some() {
            vec![Criterion::Time, Criterion::Fare]
        } else {
            vec![Criterion::Time]
        },
        max_walk_time: p.max_walk_time,
        max_bike_time: p.max_bike_time,
        max_car_time: p.max_car_time,
        max_trip_duration: p.max_trip_duration,
        walk_speed: p.walk_speed,
        bike_speed: p.bike_speed,
        max_rides: p.max_rides,
        max_lts: p.max_lts,
        fare_structure: p.fare_structure.clone(),
        max_fare: p.max_fare,
        max_options: usize::from(p.shortest_path),
        itineraries: true,
        osm_link_ids: p.osm_link_ids,
        scenario: p.scenario.clone(),
        n_threads: p.n_threads,
        cancel: p.cancel.clone(),
        ..TripOptionsParams::default()
    };
    let options = trip_options_impl(net, Some(transit), origins, destinations, &tp, cache)?;
    if p.shortest_path {
        return Ok(options
            .into_iter()
            .map(|opts| opts.into_iter().filter_map(|x| x.itinerary).collect())
            .collect());
    }
    // the alternatives list the trip by the street mode alone, as on any
    // network: at the departure time, whether or not it is the fastest of
    // some minute
    let street = ItineraryParams {
        transit_modes: Vec::new(),
        routes: None,
        ..p.clone()
    };
    let (street, _) = super::detailed_itineraries_noted(
        net,
        Some(transit),
        origins,
        destinations,
        &street,
        cache,
    )?;
    Ok(options
        .into_iter()
        .zip(street)
        .map(|(opts, street)| {
            // one per sequence of routes: the options come fastest first
            let mut keys = std::collections::HashSet::new();
            let mut its: Vec<super::Itinerary> = street;
            for it in opts.into_iter().filter_map(|x| x.itinerary) {
                let key: Vec<u32> = it
                    .legs
                    .iter()
                    .filter_map(|l| l.pattern)
                    .map(|pi| transit.0.pattern_route[pi as usize])
                    .collect();
                if !key.is_empty() && keys.insert(key) {
                    its.push(it);
                }
            }
            its.sort_by_key(|it| {
                let direct = it.legs.iter().all(|l| l.pattern.is_none());
                (i32::from(!direct), it.legs.len(), it.total_duration_s)
            });
            for (k, it) in its.iter_mut().enumerate() {
                it.option = k as u32 + 1;
            }
            its
        })
        .collect())
}

/// The trip planner's parameters for the same settings.
fn itinerary_params(p: &TripOptionsParams) -> ItineraryParams {
    ItineraryParams {
        mode: p.mode,
        transit_modes: p.transit_modes.clone(),
        routes: p.routes.clone(),
        egress_mode: p.egress_mode,
        date: p.date,
        departure_time: p.departure_time,
        time_window: p.time_window,
        suboptimal_minutes: 0,
        max_walk_time: p.max_walk_time,
        max_bike_time: p.max_bike_time,
        max_car_time: p.max_car_time,
        max_trip_duration: p.max_trip_duration,
        walk_speed: p.walk_speed,
        bike_speed: p.bike_speed,
        max_rides: p.max_rides,
        max_lts: p.max_lts,
        shortest_path: false,
        fare_structure: p.fare_structure.clone(),
        max_fare: p.max_fare,
        n_threads: p.n_threads,
        cancel: p.cancel.clone(),
        osm_link_ids: p.osm_link_ids,
        scenario: p.scenario.clone(),
        fail_fast_raptor: false,
        walk_intersections: p.timing.walk_intersections,
        stairs_time_factor: p.timing.stairs_time_factor,
        pathway_timing: p.timing.pathway_timing,
        exact_entrances: p.timing.exact_entrances,
    }
}

/// The access and egress stop searches of a pair (`findAccessPaths`,
/// `findEgressPaths`), with the legs the search starts and ends with. An
/// egress stop whose leg cannot be drawn (`EgressPath`'s
/// `InvalidOriginException`) is left out.
struct StopSearches<'a> {
    access: endpoints::Endpoint<'a>,
    egress: endpoints::Endpoint<'a>,
    egress_split: Option<Split>,
    access_legs: Vec<StopLeg>,
    egress_legs: Vec<StopLeg>,
    traces: TransferPaths,
    /// The origin `(lat, lon)`.
    origin: (f64, f64),
}

impl StopSearches<'_> {
    /// A walk to a different segment must first reach one of its ends.
    /// The access search visits every eligible edge in the same budget.
    /// Keep the direct search for all possible walks so its geometry,
    /// partial-edge costs and tie order remain unchanged.
    fn can_walk_directly(&self, limit: i32) -> bool {
        if self.access.street.mode != Mode::Walk
            || self.egress.street.mode != Mode::Walk
            || self.access.street.time_limit <= limit
        {
            return true;
        }
        let (Some(from), Some(to)) = (self.access.street.origin_split, self.egress_split) else {
            return false;
        };
        from.edge == to.edge
            || self.access.street.may_reach_vertex(to.vertex0)
            || self.access.street.may_reach_vertex(to.vertex1)
    }
}

fn connected_stops<'a>(
    planner: &'a Planner<'a>,
    sn: &search::Network,
    o: Point,
    d: Point,
    scratch: &mut Vec<u32>,
    via: &mut ViaOrders,
    walks: Option<&endpoints::Walks>,
) -> Result<StopSearches<'a>, RouteError> {
    let paths = StopPaths::from_planner(planner, sn, walks);
    let (access, access_legs) = paths.access(o, scratch, via);
    let (egress, egress_split, egress_legs) = paths.egress(d, scratch, via)?;
    Ok(StopSearches {
        access,
        egress,
        egress_split,
        access_legs,
        egress_legs,
        traces: TransferPaths::default(),
        origin: o,
    })
}

/// Street access, transfer replay and destination bounds for one pair.
/// The same state is valid for each departure or deadline on this view.
struct JourneyScan<'a> {
    planner: &'a Planner<'a>,
    sn: &'a search::Network<'a>,
    access: &'a [StopLeg],
    egress: &'a [StopLeg],
    direct: Option<(i32, i32)>,
    bounds: &'a crate::options::bounds::Bounds,
    traces: Option<&'a mut TransferPaths>,
    walks: Option<&'a endpoints::Walks>,
}
impl JourneyScan<'_> {
    /// Start with distance lower bounds. Only transfers on a surviving path
    /// need a street search. Raising their costs can reveal a new candidate,
    /// so repeat until every surviving path has been replayed. Each extra
    /// pass fixes a previously unknown directed arc. The finite table is
    /// shared by all deadline probes for one pair and cleared for the next.
    fn arrivals(
        &mut self,
        search: &mut Search,
        dep: i32,
        deadline: Option<i32>,
        ceiling: Option<&search::DepartureTable>,
    ) -> Result<Vec<Arrival>, RouteError> {
        let (planner, sn) = (self.planner, self.sn);
        loop {
            planner.p.cancel.check()?;
            let results = search.run(
                sn,
                search::Probe {
                    ceiling,
                    departure: dep,
                    deadline,
                },
                self.access,
                self.egress,
                self.direct,
                self.bounds,
                &planner.p.cancel,
            );
            planner.p.cancel.check()?;
            if !sn.cfg.timing.replay_walks() && !planner.layer.has_station_edges() {
                return Ok(results);
            }
            let mut changed = false;
            for result in &results {
                let mut k = result.label;
                while k != NONE {
                    let current = search.arena[k as usize];
                    if current.step == Step::Transfer {
                        let before = search.arena[current.back as usize];
                        let key = (before.stop, current.stop);
                        if !sn.replay_transfer(key.0, key.1) {
                            k = current.back;
                            continue;
                        }
                        if let std::collections::hash_map::Entry::Vacant(slot) =
                            search.transfer_times.entry(key)
                        {
                            let time = endpoints::Walks::transfer(
                                self.walks,
                                planner,
                                key,
                                self.traces.as_deref_mut(),
                            );
                            planner.p.cancel.check()?;
                            slot.insert(time);
                            let actual = sn.transfer_seconds(key.0, key.1, time);
                            changed |= actual > current.time - before.time;
                        }
                    }
                    k = current.back;
                }
            }
            if !changed {
                return Ok(results);
            }
        }
    }
}

/// The options of one pair.
fn plan_pair(
    sh: &Shared,
    pair: usize,
    o: (f64, f64),
    d: (f64, f64),
    worker: &mut Worker,
) -> Result<Vec<TripOption>, RouteError> {
    let Worker {
        splits: scratch,
        search,
        ..
    } = worker;
    let p = sh.p;
    if ![o.0, o.1, d.0, d.1].iter().all(|v| v.is_finite()) {
        return Ok(Vec::new());
    }
    let mut via = ViaOrders::as_stated();
    let direct_limit = sh.ip.direct_limit_s(p.timing.direct_walk_s);
    let mut searches = match (&sh.planner, &sh.search_net) {
        (Some(planner), Some(sn)) if o != d => Some(connected_stops(
            planner, sn, o, d, scratch, &mut via, sh.walks,
        )?),
        _ => None,
    };
    p.cancel.check()?;
    let direct = if searches
        .as_ref()
        .is_none_or(|s| s.can_walk_directly(direct_limit))
    {
        direct_trip(sh.net, sh.ip, o, d, scratch, &mut via, direct_limit)
    } else {
        None
    };
    let direct_values = direct
        .as_ref()
        .map(|t| {
            (
                t.sort_duration,
                if p.mode == Mode::Walk {
                    t.sort_duration
                } else {
                    0
                },
            )
        })
        .filter(|&(secs, _)| secs <= direct_limit);
    let fare_none = if p.fare_structure.is_some() { 0 } else { -1 };
    // (signature, fare, transfers, time on foot) -> merged option: the
    // same trip but for the vehicles and the wait, whose total time changes
    // with the departure minute
    type Key = (Vec<u32>, i32, u32, i32);
    let mut merged: BTreeMap<Key, Merged> = BTreeMap::new();
    let mut add = |values: Values, departure: i32, path: Option<Path>, sig: Vec<u32>| {
        let key = (sig, values.1, values.2, values.3);
        match merged.get_mut(&key) {
            Some(m) => {
                m.departures.push(departure);
                m.totals.push(values.0);
                if values.0 < m.values.0 {
                    m.values = values;
                    m.departure = departure;
                    m.path = path;
                }
            }
            None => {
                merged.insert(
                    key,
                    Merged {
                        values,
                        departure,
                        departures: vec![departure],
                        totals: vec![values.0],
                        description: description(sh.layer, p, path.as_ref()),
                        path,
                    },
                );
            }
        }
    };
    match (&sh.planner, &sh.search_net, &mut searches) {
        (Some(planner), Some(sn), Some(ss))
            if !ss.access_legs.is_empty() && !ss.egress_legs.is_empty() =>
        {
            let table = if let Some(deadline) = p.arrive_by_s {
                sn.departure_table(&ss.egress_legs, p.departure_time, deadline, &p.cancel)?
            } else {
                None
            };
            let bounds = if table.is_some() {
                crate::options::bounds::Bounds::without_rows()
            } else {
                crate::options::bounds::Bounds::for_pair(
                    sn,
                    &ss.egress_legs,
                    ss.egress.street.replayed(),
                )
            };
            search.transfer_times.clear();
            let mut scan = JourneyScan {
                walks: sh.walks,
                traces: (p.itineraries && !p.osm_link_ids).then_some(&mut ss.traces),
                planner,
                sn,
                access: &ss.access_legs,
                egress: &ss.egress_legs,
                direct: direct_values,
                bounds: &bounds,
            };
            let (first, mut verified) = if let Some(deadline) = p.arrive_by_s {
                let Some((dep, arrivals)) =
                    scan.latest(search, p.departure_time, deadline, table.as_ref())?
                else {
                    return Ok(Vec::new());
                };
                (dep, Some(arrivals))
            } else {
                (p.departure_time, None)
            };
            for dep in p.departures(o, first)? {
                p.cancel.check()?;
                let arrivals = match verified.take() {
                    Some(arrivals) => arrivals,
                    None => scan.arrivals(search, dep, p.arrive_by_s, table.as_ref())?,
                };
                let arrivals = sn.coarse_frontier(&arrivals, p.walk_resolution, p.time_resolution);
                for a in arrivals {
                    if p.arrive_by_s.is_some_and(|t| dep + a.total > t) {
                        continue;
                    }
                    if a.label == NONE {
                        let (secs, walk) = direct_values.expect("direct");
                        add(
                            (secs, fare_none, 0, walk),
                            dep,
                            None,
                            signature(sh.layer, p, None),
                        );
                        continue;
                    }
                    let path = path_of(search, &a, &ss.egress_legs, dep);
                    let fare = match sh.calc {
                        Some(c) => c.fare(&path.rides()).paid,
                        None => -1,
                    };
                    let sig = signature(sh.layer, p, Some(&path));
                    add((a.total, fare, a.transfers(), a.walk), dep, Some(path), sig);
                }
            }
            p.cancel.check()?;
        }
        _ => {
            if let Some((secs, walk)) = direct_values {
                let first = p.arrive_by_s.map_or(p.departure_time, |t| t - secs);
                if first < p.departure_time {
                    return Ok(Vec::new());
                }
                for dep in p.departures(o, first)? {
                    p.cancel.check()?;
                    add(
                        (secs, fare_none, 0, walk),
                        dep,
                        None,
                        signature(sh.layer, p, None),
                    );
                }
            }
        }
    }
    let mut list: Vec<Merged> = merged.into_values().collect();
    list.sort_by(|a, b| {
        let (ta, fa, xa, wa) = a.values;
        let (tb, fb, xb, wb) = b.values;
        (ta, fa, xa, wa, a.departure, &a.description).cmp(&(
            tb,
            fb,
            xb,
            wb,
            b.departure,
            &b.description,
        ))
    });
    if p.max_options > 0 {
        list.truncate(p.max_options);
    }
    let mut out = Vec::with_capacity(list.len());
    for (k, m) in list.into_iter().enumerate() {
        let (total, fare, transfers, walk) = m.values;
        let departure = m.departure;
        let itinerary = if p.itineraries {
            let trip = match &m.path {
                None => {
                    let mut t = direct.clone().expect("direct trip");
                    t.departure = departure;
                    if p.fare_structure.is_some() {
                        t.fares = Some((0, vec![0; t.legs.len()]));
                    }
                    Some(t)
                }
                Some(path) => {
                    let ss = searches.as_ref().expect("stop searches");
                    build_trip(sh, path, departure, total, ss, d, scratch)?
                }
            };
            trip.map(|t| {
                let mut it = super::finish(pair, vec![t]).remove(0);
                it.option = k as u32 + 1;
                it
            })
        } else {
            None
        };
        out.push(TripOption {
            pair,
            option: k as u32 + 1,
            total_time_s: total,
            total_time: minutes_1dp(total),
            fare: (fare >= 0).then(|| f64::from(fare) / 100.0),
            transfers,
            walk_time_s: walk,
            walk_time: minutes_1dp(walk),
            departure_s: departure,
            arrival_s: departure + total,
            departures: m.departures,
            totals: m.totals.iter().map(|&t| minutes_1dp(t)).collect(),
            totals_s: m.totals,
            description: m.description,
            itinerary,
        });
    }
    Ok(out)
}

/// The legs of a trip found by the search, as `Trip.augment` builds those
/// of R5's McRAPTOR trips.
fn build_trip(
    sh: &Shared,
    path: &Path,
    departure: i32,
    total: i32,
    ss: &StopSearches,
    d: (f64, f64),
    scratch: &mut Vec<u32>,
) -> Result<Option<Trip>, RouteError> {
    let planner = sh.planner.as_ref().expect("planner");
    let rides = path.rides();
    let mut n_rides = 0;
    let mut fare_now = 0;
    let mut legs = Vec::with_capacity(path.legs.len());
    for l in &path.legs {
        match *l {
            PathLeg::Ride {
                trip,
                pattern,
                board_pos,
                alight_pos,
                board_time,
                alight_time,
                wait,
                expected,
                stay_seated,
            } => {
                n_rides += usize::from(!stay_seated);
                fare_now = sh.calc.map_or(0, |c| c.fare(&rides[..n_rides]).paid);
                legs.push(RawLeg::Ride {
                    stay_seated,
                    pattern,
                    board_pos,
                    alight_pos,
                    trip: trip as i32,
                    duration: alight_time - board_time,
                    wait,
                    fare: fare_now,
                    expected,
                });
            }
            PathLeg::Walk { from, to, secs } => legs.push(RawLeg::Walk {
                from,
                to,
                duration: secs,
                fare: fare_now,
            }),
        }
    }
    let raw = RawTrip {
        direct: None,
        departure,
        duration: total,
        fare: fare_now,
        legs,
    };
    let mut result = planner.augment(
        raw,
        ss.access.for_stop(path.access_stop),
        ss.egress.for_stop(path.egress_stop),
        ss.egress_split.as_ref(),
        ss.origin,
        d,
        sh.calc.is_some(),
        Some(&ss.traces),
        scratch,
    )?;
    // Street geometry excludes station traversal. Preserve the searched
    // duration, including that traversal, for both boundary legs.
    if let Some(trip) = &mut result {
        if let Some(first) = trip.legs.first_mut().filter(|l| l.ride.is_none()) {
            first.duration = path.access_secs;
        }
        if let Some(last) = trip.legs.last_mut().filter(|l| l.ride.is_none()) {
            last.duration = path.egress_secs;
        }
        trip.duration = trip.legs.iter().map(|l| l.duration + l.wait).sum();
    }
    Ok(result)
}
