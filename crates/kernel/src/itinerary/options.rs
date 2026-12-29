// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Pair street searches with a shared service index. Merge the selected
//! clocks into options before reconstructing their detailed paths.

mod clocks;
mod endpoints;
mod frequency;
mod groups;
mod reconstruct;

use super::direct_trip;
use super::geom::minutes_1dp;
use super::transfer_paths::TransferPaths;
use super::transit::Planner;
use crate::fares::incremental::FareModel;
use crate::fares::FareCalculator;
use crate::options::search::{self, Arrival, Search, Step, StopLeg, NONE};
use crate::options::{Criteria, TripOption, TripOptionsParams};
use crate::street::link::Split;
use crate::street::p2p::Router;
use crate::street::{Mode, StreetNetwork};
use crate::transit::matrix::TransitData;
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
use groups::{Groups, Values};
use reconstruct::build_trip;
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
    p.check().map_err(RouteError::Invalid)?;
    if matches!(p.sampling, crate::DepartureSampling::Origin { .. }) {
        crate::transit::sampling::check(p.time_window * 60, p.time_window)?;
    }
    let criteria = Criteria::of(&p.resolved_criteria()?);
    let margin = search::Margin::for_options(p, transit.map(|(layer, _)| layer), criteria)?;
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
        p,
    };
    if !p.transit_modes.is_empty() {
        let Some((layer, data)) = transit else {
            return Err(RouteError::Invalid(
                "public transport options need the network's transit layer".into(),
            ));
        };
        let planner = Planner::new(net, layer, data, p)?;
        let track_fare = criteria.fare || p.max_fare.is_finite();
        let fare = match (&calc, track_fare) {
            (Some(c), true) => Some(FareModel::new(c)),
            _ => None,
        };
        let walk_mms = (p.req().walk * 1000.0f32) as i32;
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
        let mut sn = match work {
            Work::Pairs(..) => search::Network::new(
                layer,
                &data.transfers,
                &planner.allowed,
                &planner.active,
                fare,
                cfg,
                cache.index.reader(&p.cancel),
            ),
            Work::Frequency => search::Network::for_rates(
                layer,
                &data.transfers,
                &planner.allowed,
                &planner.active,
                cfg,
                cache.index.reader(&p.cancel),
            ),
        }?;
        sn.margin = margin;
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
    walks: Option<&endpoints::Walks>,
) -> StopSearches<'a> {
    let paths = StopPaths::from_planner(planner, sn, walks);
    let (access, access_legs) = paths.access(o, scratch);
    let (egress, egress_split, egress_legs) = paths.egress(d, scratch);
    StopSearches {
        access,
        egress,
        egress_split,
        access_legs,
        egress_legs,
        traces: TransferPaths::default(),
        origin: o,
    }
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
            if search.label_limit_hit {
                return Err(RouteError::Invalid(
                    "route alternative search exceeded max_labels".into(),
                ));
            }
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
    let direct_limit = sh.p.direct_limit_s(p.timing.direct_walk_s);
    let mut searches = match (&sh.planner, &sh.search_net) {
        (Some(planner), Some(sn)) if o != d => {
            Some(connected_stops(planner, sn, o, d, scratch, sh.walks))
        }
        _ => None,
    };
    p.cancel.check()?;
    let direct = if searches
        .as_ref()
        .is_none_or(|s| s.can_walk_directly(direct_limit))
    {
        direct_trip(sh.net, sh.p, o, d, scratch, direct_limit)
    } else {
        None
    };
    let direct_values = direct
        .as_ref()
        .map(|t| {
            (
                t.duration,
                if p.mode == Mode::Walk { t.duration } else { 0 },
            )
        })
        .filter(|&(secs, _)| secs <= direct_limit);
    let mut groups = Groups::new(sh);
    let include_street = p.separate_street || p.grouping != crate::OptionGrouping::Stops;
    if let Some((secs, walk)) = direct_values.filter(|_| include_street) {
        groups.direct(p.departure_time, secs, walk);
    }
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
                    &p.cancel,
                )?
            };
            search.transfer_times.clear();
            let mut scan = JourneyScan {
                walks: sh.walks,
                traces: (p.itineraries && !p.osm_link_ids).then_some(&mut ss.traces),
                planner,
                sn,
                access: &ss.access_legs,
                egress: &ss.egress_legs,
                direct: direct_values.filter(|_| !p.separate_street),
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
                let arrivals = if sn.margin.is_none() {
                    sn.coarse_frontier(&arrivals, p.walk_resolution, p.time_resolution)
                } else {
                    arrivals
                };
                for a in arrivals {
                    if p.arrive_by_s.is_some_and(|t| dep + a.total > t) {
                        continue;
                    }
                    if a.label == NONE {
                        if !include_street {
                            let (secs, walk) = direct_values.expect("direct");
                            groups.direct(dep, secs, walk);
                        }
                        continue;
                    }
                    let path = path_of(search, &a, &ss.egress_legs, dep);
                    let fare = match sh.calc {
                        Some(c) => c.fare(&path.rides()).paid,
                        None => -1,
                    };
                    groups.add(
                        Values {
                            total: a.total,
                            fare,
                            transfers: a.transfers(),
                            walk: a.walk,
                        },
                        dep,
                        Some(path),
                    );
                }
            }
            p.cancel.check()?;
        }
        _ => {
            if let Some((secs, walk)) = direct_values.filter(|_| !include_street) {
                let first = p.arrive_by_s.map_or(p.departure_time, |t| t - secs);
                if first < p.departure_time {
                    return Ok(Vec::new());
                }
                for dep in p.departures(o, first)? {
                    p.cancel.check()?;
                    groups.direct(dep, secs, walk);
                }
            }
        }
    }
    let list = groups.ranked();
    let mut out = Vec::with_capacity(list.len());
    for (k, m) in list.into_iter().enumerate() {
        let Values {
            total,
            fare,
            transfers,
            walk,
        } = m.values;
        let departure = m.departure;
        let itinerary = if p.itineraries {
            let trip = match &m.path {
                None => {
                    let mut t = direct.clone().expect("direct trip");
                    t.departure = departure;
                    if p.fare_structure.is_some() {
                        t.fares = Some((0, vec![0; t.legs.len()]));
                    }
                    t
                }
                Some(path) => {
                    let ss = searches.as_ref().expect("stop searches");
                    build_trip(sh, path, departure, ss, d, scratch)?
                }
            };
            Some(trip.finish(pair, k as u32 + 1))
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
