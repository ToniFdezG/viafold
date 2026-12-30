// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Per-departure travel times with the routes ridden:
//! `expanded_travel_time_matrix()` and `arrival_travel_time_matrix()` with
//! public transport in `mode` (the modes, access and egress of
//! [`TransitParams`]). A record without public transport has the access
//! mode as its routes (`[WALK]`, `[BICYCLE]`, `[CAR]`: Java's
//! `directModes.toString()`).
//!
//! Both are one R5 regional task per origin with `includePathResults`:
//! the RAPTOR search keeps a path to every stop at every iteration
//! (`FastRaptorWorker.retainPaths`), propagation keeps the path and egress
//! behind each destination's best time per iteration
//! (`PerTargetPropagater.propagateTransit`), and `TravelTimeReducer
//! .recordPathsForTarget` turns them into one record per iteration. The
//! ported `TravelTimeMatrixComputer` (see LICENSE-THIRD-PARTY; the offsets
//! below are those of its bytecode)
//! then breaks each record down into minutes (`extractPathResults`), sorts
//! the records of each departure minute (`PATH_ORDER`) and numbers them as
//! draws (`populateTravelTimesBreakdown`), or for arrival keeps the latest
//! departure that arrives in time (`filterLatestBeforeArrivalTime`). The R
//! wrappers finally blank out rows whose `total_time` exceeds
//! `max_trip_duration`.

use super::egress::{mode_egress_tables, Targets};
use super::matrix::{
    civil_from_days, days_from_civil, egress_seconds, validate_date, weekday, Access, TransitData,
    TransitParams,
};
use super::raptor::{self, Filtered, Leg, PathArena, RaptorRequest, NO_PATH, UNREACHED};
use super::TransitLayer;
use crate::jcompat::TroveIntKeys;
use crate::street::link::{link_points, Split};
use crate::street::router::{worker_threads, Mode};
use crate::street::StreetNetwork;
use crate::{CancelToken, RouteError};
use std::cmp::Ordering;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::sync::Arc;

/// R5 refuses path results for more destinations than this
/// (`PathResult.MAX_PATH_DESTINATIONS`).
pub const MAX_PATH_DESTINATIONS: usize = 5_000;

/// Bound on `iterations x stops` kept per origin (4 bytes each), so that a
/// huge `time_window` or `draws_per_minute` errors out instead of
/// exhausting memory.
const MAX_ITERATION_STOPS: u64 = 1 << 28;

/// One trip, every time in minutes with one decimal.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Breakdown {
    /// Walking from the origin to the first stop (or the whole walk of a
    /// walk-only trip).
    pub access_time: f64,
    /// Waiting at stops, the first boarding included.
    pub wait_time: f64,
    /// In vehicles.
    pub ride_time: f64,
    /// Walking between stops.
    pub transfer_time: f64,
    /// Walking from the last stop to the destination.
    pub egress_time: f64,
    /// Route ids joined by `|`, or `[WALK]` for a walk-only trip.
    pub routes: String,
    /// Vehicles boarded.
    pub n_rides: u32,
    /// Total travel time: the sum of the five times
    /// above rounded to one decimal (when that sum is 0, the trip's own
    /// total, rounded).
    pub total_time: f64,
}

/// One row of an expanded or arrival matrix (the origin is the row's place
/// in [`ExpandedMatrix`]).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ExpandedRow {
    /// Destination index.
    pub to: u32,
    /// Departure, seconds after midnight of the service day (can exceed
    /// 24 h for an arrival search crossing midnight).
    pub departure: i32,
    /// 1-based rank of the trip among the departure minute's draws.
    pub draw: u32,
    /// `None` when there is no trip within `max_trip_duration`.
    pub trip: Option<Breakdown>,
}

/// The rows of an expanded or arrival matrix, origin by origin, each
/// origin's rows in a fixed order (see [`expanded_travel_time_matrix`](crate::expanded_travel_time_matrix) and
/// [`arrival_travel_time_matrix`](crate::arrival_travel_time_matrix)).
#[derive(Debug, Clone, PartialEq)]
pub struct ExpandedMatrix {
    rows: Vec<Vec<ExpandedRow>>,
    destinations: usize,
}

impl ExpandedMatrix {
    /// Number of destinations before filtering or grouping paths.
    pub fn n_destinations(&self) -> usize {
        self.destinations
    }

    /// Number of origins.
    pub fn n_origins(&self) -> usize {
        self.rows.len()
    }

    /// Number of rows, all origins together.
    pub fn n_rows(&self) -> usize {
        self.rows.iter().map(Vec::len).sum()
    }

    /// The rows of origin `origin` (an index in the order the origins were
    /// given). Panics when `origin` is out of range.
    pub fn origin(&self, origin: usize) -> &[ExpandedRow] {
        &self.rows[origin]
    }

    /// Each origin's rows, in origin order.
    pub fn origins(&self) -> impl ExactSizeIterator<Item = &[ExpandedRow]> + '_ {
        self.rows.iter().map(Vec::as_slice)
    }

    /// Each origin's rows, in origin order, without copying.
    pub fn into_vec(self) -> Vec<Vec<ExpandedRow>> {
        self.rows
    }
}

/// `Math.round(double)` for the values met here: the nearest integer,
/// ties towards positive infinity.
fn java_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// `PathBreakdown.roundTo1Place`: `Math.round(x * 10) / 10.0`.
fn round1(x: f64) -> f64 {
    java_round(x * 10.0) / 10.0
}

/// `(double)((float) seconds / 60f)`, the minutes conversion of
/// `extractPathResults` (offs 213-218 and alike).
fn minutes_f32(seconds: i32) -> f64 {
    f64::from(seconds as f32 / 60.0f32)
}

/// The ported `TravelTimeMatrixComputer$PathBreakdown` with its raw
/// (unrounded) minute fields.
#[derive(Debug, Clone)]
struct PathBreakdown {
    access: f64,
    wait: f64,
    ride: f64,
    transfer: f64,
    egress: f64,
    total: f64,
    /// Shared between the records of one path.
    routes: Arc<str>,
    n_rides: u32,
}

impl PathBreakdown {
    /// A walk-only record: every component 0, `routes = directModes`
    /// (`walk_routes` holds `[WALK]`).
    fn walk(walk_routes: &Arc<str>, total: f64) -> Self {
        PathBreakdown {
            access: 0.0,
            wait: 0.0,
            ride: 0.0,
            transfer: 0.0,
            egress: 0.0,
            total,
            routes: walk_routes.clone(),
            n_rides: 0,
        }
    }

    /// `PathBreakdown.unreachable()`: total `Integer.MAX_VALUE` minutes.
    fn unreachable(walk_routes: &Arc<str>) -> Self {
        Self::walk(walk_routes, f64::from(i32::MAX))
    }

    /// The `total_time` of the row of the result: the rounded sum of the
    /// rounded components when positive (`getCombinedTravelTime`), else
    /// the rounded total.
    fn reported_total(&self) -> f64 {
        let combined = round1(
            round1(self.access)
                + round1(self.wait)
                + round1(self.ride)
                + round1(self.transfer)
                + round1(self.egress),
        );
        if combined > 0.0 {
            combined
        } else {
            round1(self.total)
        }
    }

    /// The row of the result (`addPathToDataframe`): `total_time` is the
    /// rounded sum of the rounded components when positive
    /// (`getCombinedTravelTime`), else the rounded total; the caller then
    /// sets the row to `None` when `total_time > max_trip_duration`.
    fn report(&self, max_trip_min: i32) -> Option<Breakdown> {
        let (a, w, r, t, e) = (
            round1(self.access),
            round1(self.wait),
            round1(self.ride),
            round1(self.transfer),
            round1(self.egress),
        );
        let total = self.reported_total();
        (total <= f64::from(max_trip_min)).then(|| Breakdown {
            access_time: a,
            wait_time: w,
            ride_time: r,
            transfer_time: t,
            egress_time: e,
            routes: self.routes.to_string(),
            n_rides: self.n_rides,
            total_time: total,
        })
    }
}

/// `PATH_ORDER`: total time, routes (Java `String.compareTo`, UTF-16 code
/// units), then access, wait, ride, transfer and egress (`Double.compare`).
fn path_order(a: &PathBreakdown, b: &PathBreakdown) -> Ordering {
    a.total
        .total_cmp(&b.total)
        .then_with(|| a.routes.encode_utf16().cmp(b.routes.encode_utf16()))
        .then_with(|| a.access.total_cmp(&b.access))
        .then_with(|| a.wait.total_cmp(&b.wait))
        .then_with(|| a.ride.total_cmp(&b.ride))
        .then_with(|| a.transfer.total_cmp(&b.transfer))
        .then_with(|| a.egress.total_cmp(&b.egress))
}

/// The records of one destination: transit records per departure minute
/// (sorted by `PATH_ORDER`) and walk-only records (`DIRECT_KEY = -1`).
#[derive(Default)]
struct DestinationPaths {
    /// Indexed by minute of the window (0 = first departure); a minute's
    /// list is filled when [`Records::minute`] first asks for it.
    by_minute: Vec<Vec<PathBreakdown>>,
    /// Whether `by_minute[k]` has been filled.
    built: Vec<bool>,
    walk: Vec<PathBreakdown>,
}

/// What the transit records of a destination are built from: the best
/// path and egress behind each iteration's time after propagation.
struct TransitSource<'a> {
    layer: &'a TransitLayer,
    paths: &'a PathArena,
    best: &'a [i32],
    best_path: &'a [u32],
    best_egress: &'a [i32],
    access_time: &'a [i32],
    /// The route list of each path, built once per path and origin.
    routes: &'a mut [Option<Arc<str>>],
    per_minute: usize,
    to_time: i32,
}

/// One destination's records as the callers of [`Context::origin_paths`]
/// read them: the walk-only records, sorted, and each minute's transit
/// records, built and sorted on first request. The arrival search usually
/// reads only the last minutes of its window, so the other minutes are
/// never built; the expanded matrix reads them all.
pub(crate) struct Records<'a> {
    dp: &'a mut DestinationPaths,
    src: Option<TransitSource<'a>>,
    /// Whether some iteration reached the destination by transit.
    has_transit: bool,
}

impl Records<'_> {
    fn is_empty(&self) -> bool {
        self.dp.walk.is_empty() && !self.has_transit
    }

    fn walk(&self) -> &[PathBreakdown] {
        &self.dp.walk
    }

    /// The transit records of departure minute `k` (0 = first departure)
    /// in `PATH_ORDER`: one per iteration of that minute with a transit
    /// path, in iteration order before the (stable) sort, as
    /// `extractPathResults` adds them.
    fn minute(&mut self, k: usize) -> Result<&[PathBreakdown], String> {
        if !self.dp.built[k] {
            let list = &mut self.dp.by_minute[k];
            list.clear();
            if let Some(s) = &mut self.src {
                // iterations run from the latest minute down
                let block = self.dp.built.len() - 1 - k;
                let dep = s.to_time - 60 * (1 + block as i32);
                let end = ((block + 1) * s.per_minute).min(s.best_path.len());
                for i in block * s.per_minute..end {
                    let path_k = s.best_path[i];
                    if path_k == NO_PATH {
                        continue;
                    }
                    let path = s.paths.legs(path_k);
                    let routes = s.routes[path_k as usize]
                        .get_or_insert_with(|| route_list(s.layer, path))
                        .clone();
                    list.push(transit_breakdown(
                        path,
                        routes,
                        dep,
                        s.access_time,
                        s.best_egress[i],
                        s.best[i],
                    )?);
                }
                list.sort_by(path_order); // stable, as `List.sort`
            }
            self.dp.built[k] = true;
        }
        Ok(&self.dp.by_minute[k])
    }
}

/// What every origin shares.
pub(crate) struct Context<'a> {
    net: &'a StreetNetwork,
    /// The scenario's network, which the access and direct searches run on
    /// (`None`: they run on `net`).
    scen: Option<StreetNetwork>,
    layer: &'a TransitLayer,
    data: &'a TransitData,
    filtered: Filtered<'a>,
    p: &'a TransitParams,
    dest_splits: Vec<Option<Split>>,
    /// Per destination, `(stop, egress seconds)` in the iteration order of
    /// R5's per-point `TIntIntHashMap` (`EgressCostTable
    /// .destructivelyTransposeForPropagationAsNeeded`): ties between stops
    /// are won by the first one met. Stops at or beyond the egress limit
    /// are left out.
    egress: Vec<Vec<(u32, i32)>>,
    /// Stops within egress reach of some destination.
    retain: Vec<bool>,
    walk_mms: i32,
    /// The access and direct street search.
    access: Access,
    /// `[WALK]` (`[BICYCLE]`, `[CAR]`), the routes of a record without
    /// public transport: Java's `directModes.toString()`.
    walk_routes: Arc<str>,
    /// The draws per minute (`populateExpandedResults` offs 13-46):
    /// `numberOfMonteCarloDraws / timeWindowSize` with frequencies, else 1.
    draws_per_minute: usize,
    /// Frequency-based vehicles are boarded at their expected times, one
    /// iteration per minute, instead of at random offsets
    /// ([`Context::with_expected_waits`]).
    expected: bool,
}

impl<'a> Context<'a> {
    fn new(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        destinations: &[(f64, f64)],
        p: &'a TransitParams,
    ) -> Result<Self, RouteError> {
        validate(layer, destinations.len(), p, false).map_err(RouteError::Invalid)?;
        Self::build(net, layer, data, destinations, p, false)
    }

    fn build(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        destinations: &[(f64, f64)],
        p: &'a TransitParams,
        expected: bool,
    ) -> Result<Self, RouteError> {
        p.cancel.check()?;
        let active = layer.active_services(p.date, weekday(p.date));
        let allowed = layer
            .allowed_patterns(&active, &p.transit_modes, p.routes.as_ref())
            .map_err(RouteError::Invalid)?;
        let filtered = Filtered::new(layer, &active, &allowed, &p.cancel)?;
        let walk_speed = (p.walk_speed * 5.0 / 18.0) as f32;
        let walk_mms = (walk_speed * 1000.0f32) as i32;
        let link = |mode| {
            link_points(
                net,
                destinations.len(),
                |j| destinations[j],
                mode,
                p.n_threads,
                &p.cancel,
            )
            .ok_or(RouteError::Cancelled)
        };
        // the destinations by the egress mode (walking) and, for the
        // direct times, by the access mode
        let egress_splits = link(p.egress_mode)?;
        let egress = if p.egress_mode == Mode::Walk {
            data.last_mile.tables(
                net,
                destinations,
                &egress_splits,
                p.n_threads,
                (walk_mms.saturating_mul(p.max_walk_time * 60), walk_mms),
                &p.cancel,
            )
        } else {
            mode_egress_tables(
                net,
                layer,
                p.egress_mode,
                Targets::Points(destinations),
                &egress_splits,
                p.n_threads,
                &p.cancel,
            )
        }
        .ok_or(RouteError::Cancelled)?;
        let dest_splits = if p.mode == p.egress_mode {
            egress_splits
        } else {
            link(p.mode)?
        };
        let scen =
            crate::street::scenario::scenario_network(net, &p.scenario, p.mode == Mode::Car)?;
        let access = Access::new(scen.as_ref().unwrap_or(net), p);
        let seconds = egress_seconds(p);
        let mut retain = vec![false; layer.stop_ids.len()];
        let egress = egress
            .into_iter()
            .map(|table| {
                // `table` is in increasing stop order, the order R5 puts the
                // stops into the map; the stops beyond the egress limit are
                // skipped afterwards, in propagation.
                let mut keys = TroveIntKeys::new();
                for &(s, _) in &table {
                    keys.insert(s as i32);
                    retain[s as usize] = true;
                }
                keys.iteration_order()
                    .filter_map(|s| {
                        let i = table
                            .binary_search_by_key(&(s as u32), |&(t, _)| t)
                            .expect("stop in egress table");
                        let (stop, cost) = table[i];
                        Some((stop, seconds(cost)?))
                    })
                    .collect()
            })
            .collect();
        let draws_per_minute = if layer.has_frequencies && !expected {
            ((p.time_window * p.draws_per_minute) / p.time_window) as usize
        } else {
            1
        };
        Ok(Context {
            net,
            scen,
            layer,
            data,
            filtered,
            p,
            dest_splits,
            egress,
            retain,
            walk_mms,
            walk_routes: format!("[{}]", access.mode().r5_name()).into(),
            access,
            draws_per_minute,
            expected,
        })
    }

    /// The records of every destination `j` with `wanted(j)` from origin
    /// `(lat, lon)`, handed to `on_destination(j, records)` in destination
    /// order; `false` when the origin is not linked (R5 then reports
    /// nothing).
    pub(crate) fn origin_paths(
        &self,
        lat: f64,
        lon: f64,
        sc: &mut OriginScratch,
        wanted: impl Fn(usize) -> bool,
        mut on_destination: impl FnMut(usize, &mut Records) -> Result<(), String>,
    ) -> Result<bool, RouteError> {
        let p = self.p;
        let m = p.max_trip_duration;
        let max_t = m * 60;
        let tw = p.time_window as usize;
        if !self.access.search(
            self.scen.as_ref().unwrap_or(self.net),
            self.layer,
            (lat, lon),
            &self.dest_splits,
            &mut sc.search,
            &mut sc.access,
        )? {
            return Ok(false);
        }
        let direct = &sc.access.direct;
        let access = &sc.access.stops;
        let dp = &mut sc.records;
        dp.by_minute.resize_with(tw, Vec::new);
        dp.built.resize(tw, false);
        let clear = |dp: &mut DestinationPaths| {
            dp.built.iter_mut().for_each(|b| *b = false);
            dp.walk.clear();
        };
        if access.is_empty() {
            // No stop reached: R5 records the direct time as every percentile
            // and no path result (`TravelTimeComputer.java:304-315`); the result then
            // has a walk record of `percentile minutes` when <= M
            // (`extractPathResults` offs 528-604; totalTime is `(double)
            // minutes`).
            for (j, &d) in direct.iter().enumerate() {
                p.cancel.check()?;
                if !wanted(j) {
                    continue;
                }
                clear(dp);
                let minutes = if d == UNREACHED { UNREACHED } else { d / 60 };
                if minutes <= m {
                    dp.walk
                        .push(PathBreakdown::walk(&self.walk_routes, f64::from(minutes)));
                }
                let mut rec = Records {
                    dp: &mut *dp,
                    src: None,
                    has_transit: false,
                };
                on_destination(j, &mut rec).map_err(RouteError::Invalid)?;
            }
            p.cancel.check()?;
            return Ok(true);
        }
        let req = RaptorRequest {
            from_time: p.departure_time,
            time_window: p.time_window,
            max_rides: p.max_rides,
            max_duration: max_t,
            walk_mms: self.walk_mms,
            max_walk_min: p.max_walk_time,
            monte_carlo_draws: if self.expected {
                0
            } else {
                p.time_window * p.draws_per_minute
            },
            seed: p.seed,
            origin: (lat, lon),
        };
        let search = if self.expected {
            raptor::route_expected_paths_into
        } else {
            raptor::route_paths_into
        };
        search(
            self.layer,
            &self.data.transfers,
            &self.filtered,
            access,
            &req,
            &self.retain,
            &p.cancel,
            &mut sc.times,
            &mut sc.arena,
        );
        p.cancel.check()?;
        let (times, paths) = (&sc.times, &sc.arena);
        let n_stops = self.layer.stop_ids.len();
        // Per stop, the least duration over the iterations: a lower bound
        // on every candidate through that stop.
        let stop_min = &mut sc.stop_min;
        stop_min.clear();
        stop_min.resize(n_stops, UNREACHED);
        for row in times.chunks_exact(n_stops.max(1)) {
            for (m, &t) in stop_min.iter_mut().zip(row) {
                *m = (*m).min(t);
            }
        }
        let stop_min = &*stop_min;
        let per_minute = if self.expected {
            1
        } else {
            req.iterations_per_minute(self.layer.has_frequencies)
                .map_err(RouteError::Invalid)?
        };
        let n_iter = times.len() / n_stops.max(1);
        let to_time = p.departure_time + p.time_window * 60;
        let mut access_time = vec![-1; self.layer.stop_ids.len()];
        for &(s, t) in access {
            access_time[s as usize] = t;
        }
        // The route list of each path, built once per path.
        let mut routes: Vec<Option<Arc<str>>> = vec![None; paths.len()];
        let mut best = vec![0; n_iter];
        let mut best_path: Vec<u32> = vec![NO_PATH; n_iter];
        let mut best_egress = vec![0; n_iter];
        for (j, &d) in direct.iter().enumerate() {
            p.cancel.check()?;
            if !wanted(j) {
                continue;
            }
            best.iter_mut().for_each(|t| *t = d);
            best_path.iter_mut().for_each(|x| *x = NO_PATH);
            propagate(
                &self.egress[j],
                times,
                stop_min,
                n_stops,
                paths,
                max_t,
                &mut best,
                &mut best_path,
                &mut best_egress,
            );
            // `recordPathsForTarget` + `extractPathResults`: the walk-only
            // records now, the transit ones per minute on request.
            clear(dp);
            for i in 0..n_iter {
                if best_path[i] == NO_PATH && best[i] < UNREACHED {
                    dp.walk
                        .push(PathBreakdown::walk(&self.walk_routes, minutes_f32(best[i])));
                }
            }
            dp.walk.sort_by(path_order);
            let mut rec = Records {
                dp: &mut *dp,
                has_transit: best_path.iter().any(|&k| k != NO_PATH),
                src: Some(TransitSource {
                    layer: self.layer,
                    paths,
                    best: &best,
                    best_path: &best_path,
                    best_egress: &best_egress,
                    access_time: &access_time,
                    routes: &mut routes,
                    per_minute,
                    to_time,
                }),
            };
            on_destination(j, &mut rec).map_err(RouteError::Invalid)?;
        }
        p.cancel.check()?;
        Ok(true)
    }
}

/// Per-thread buffers reused across origins.
#[derive(Default)]
pub(crate) struct OriginScratch {
    search: super::matrix::AccessScratch,
    access: super::matrix::AccessTimes,
    records: DestinationPaths,
    /// RAPTOR durations, iteration-major, and paths.
    times: Vec<i32>,
    arena: PathArena,
    /// Per stop, the least of `times` over the iterations.
    stop_min: Vec<i32>,
}

/// `PerTargetPropagater.propagateTransit` for one destination, keeping the
/// path (an index into `paths.paths`) and egress time behind each
/// iteration's best time. Only a strict improvement replaces them, so equal
/// times keep the stop met first. `stop_min[s]` is the least of stop `s`'s
/// durations over the iterations.
#[allow(clippy::too_many_arguments)]
fn propagate(
    egress: &[(u32, i32)],
    times: &[i32],
    stop_min: &[i32],
    n_stops: usize,
    paths: &PathArena,
    max_t: i32,
    best: &mut [i32],
    best_path: &mut [u32],
    best_egress: &mut [i32],
) {
    // No candidate at or above `bound` replaces anything: the smaller of
    // max_t and the worst time so far (only strict improvements count).
    let mut bound = best.iter().copied().max().map_or(max_t, |w| max_t.min(w));
    for &(stop, e) in egress {
        // every iteration's candidate through this stop is at least its
        // least duration plus the egress walk
        if stop_min[stop as usize].saturating_add(e) >= bound {
            continue;
        }
        let mut worst = 0;
        for (i, t) in best.iter_mut().enumerate() {
            let ts = times[i * n_stops + stop as usize];
            if ts < max_t && ts < *t {
                // saturating: past i32::MAX is past max_t
                let c = ts.saturating_add(e);
                if c < max_t && c < *t {
                    *t = c;
                    if let Some(k) = paths.index(i, stop as usize) {
                        best_path[i] = k;
                        best_egress[i] = e;
                    }
                }
            }
            worst = worst.max(*t);
        }
        bound = max_t.min(worst);
    }
}

/// The routes of a path joined by `|`.
fn route_list(layer: &TransitLayer, path: &[Leg]) -> Arc<str> {
    path.iter()
        .map(|l| layer.patterns[l.pattern as usize].route_id.as_str())
        .collect::<Vec<_>>()
        .join("|")
        .into()
}

/// The breakdown of one transit iteration (`extractPathResults` offs
/// 162-393): access to the first boarding stop, waits derived from the
/// departure (`Path.computeWaitTimes`), rides, transfers and egress.
fn transit_breakdown(
    path: &[Leg],
    routes: Arc<str>,
    departure: i32,
    access_time: &[i32],
    egress: i32,
    total: i32,
) -> Result<PathBreakdown, String> {
    let [access, wait, ride, transfer] = transit_seconds(path, departure, access_time)?;
    Ok(PathBreakdown {
        access: minutes_f32(access),
        wait: minutes_f32(wait),
        ride: minutes_f32(ride),
        transfer: minutes_f32(transfer),
        egress: minutes_f32(egress),
        total: minutes_f32(total),
        routes,
        n_rides: path.iter().filter(|l| !l.stay_seated).count() as u32,
    })
}

/// The seconds of access, waiting, riding and walking between stops of a
/// transit path left at `departure`.
fn transit_seconds(path: &[Leg], departure: i32, access_time: &[i32]) -> Result<[i32; 4], String> {
    let access = path
        .first()
        .map(|l| access_time[l.board_stop as usize])
        .filter(|&t| t >= 0)
        .ok_or("path without access to its first boarding stop")?;
    // `TransitPath::wait_times`, summed
    let mut ready = departure + access;
    let mut wait: i32 = 0;
    let mut dwell = 0;
    for l in path {
        ready += l.transfer_time;
        let w = l.board_time - ready;
        if w < 0 {
            return Err("path with a negative wait".into());
        }
        if l.stay_seated {
            dwell += w;
        } else {
            wait += w;
        }
        ready = l.board_time + l.ride_time;
    }
    Ok([
        access,
        wait,
        dwell + path.iter().map(|l| l.ride_time).sum::<i32>(),
        path.iter().map(|l| l.transfer_time).sum(),
    ])
}

/// `expected`: the checks of [`Context::with_expected_waits`], whose
/// destinations are not limited and whose minutes have one iteration.
fn validate(
    layer: &TransitLayer,
    n_destinations: usize,
    p: &TransitParams,
    expected: bool,
) -> Result<(), String> {
    if !expected && n_destinations > MAX_PATH_DESTINATIONS {
        return Err(format!(
            "at most {MAX_PATH_DESTINATIONS} destinations are supported with paths"
        ));
    }
    // the bounds shared with the plain matrix (they also keep the walk
    // speed a non-zero divisor); percentiles are not used here
    p.check()?;
    let per_minute = if layer.has_frequencies && !expected {
        p.draws_per_minute as u64
    } else {
        1
    };
    let cells = p.time_window as u64 * per_minute * (layer.stop_ids.len() as u64).max(1);
    if cells > MAX_ITERATION_STOPS {
        return Err("time_window x draws_per_minute is too large for this network".into());
    }
    Ok(())
}

/// Run `f` for every origin on `n_threads` threads, results in origin
/// order; `Cancelled` when `cancel` is, and then the workers stop before
/// their next origin.
fn per_origin<T: Send>(
    origins: &[(f64, f64)],
    n_threads: usize,
    cancel: &CancelToken,
    f: impl Fn(f64, f64, &mut OriginScratch) -> Result<T, RouteError> + Sync,
) -> Result<Vec<T>, RouteError> {
    let n_threads = worker_threads(n_threads, origins.len());
    let next = AtomicUsize::new(0);
    let done: Vec<Vec<(usize, Result<T, RouteError>)>> = crate::sys::scoped(0..n_threads, |_| {
        let mut done = Vec::new();
        let mut scratch = OriginScratch::default();
        while !cancel.is_cancelled() {
            let i = next.fetch_add(1, AtomicOrdering::Relaxed);
            if i >= origins.len() {
                break;
            }
            let (lat, lon) = origins[i];
            done.push((i, f(lat, lon, &mut scratch)));
        }
        done
    });
    cancel.check()?;
    let mut out: Vec<Option<T>> = (0..origins.len()).map(|_| None).collect();
    for (i, r) in done.into_iter().flatten() {
        out[i] = Some(r?);
    }
    Ok(out
        .into_iter()
        .map(|r| r.expect("every origin routed"))
        .collect())
}

/// The work of [`crate::expanded_travel_time_matrix`].
pub(crate) fn expanded_travel_time_matrix(
    net: &StreetNetwork,
    layer: &TransitLayer,
    data: &TransitData,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    p: &TransitParams,
) -> Result<ExpandedMatrix, RouteError> {
    let ctx = Context::new(net, layer, data, destinations, p)?;
    let dpm = ctx.draws_per_minute;
    let m = p.max_trip_duration;
    per_origin(origins, p.n_threads, &p.cancel, |lat, lon, scratch| {
        let mut rows = Vec::new();
        ctx.origin_paths(
            lat,
            lon,
            scratch,
            |_| true,
            |j, dp| {
                if dp.is_empty() {
                    return Ok(());
                }
                let walk_first = dp.walk().first().cloned();
                for k in 0..p.time_window as usize {
                    let departure = p.departure_time + 60 * k as i32;
                    let mut draw = 0;
                    for pb in dp.minute(k)? {
                        draw += 1;
                        rows.push(ExpandedRow {
                            to: j as u32,
                            departure,
                            draw,
                            trip: pb.report(m),
                        });
                    }
                    if (draw as usize) < dpm {
                        let filler = walk_first
                            .clone()
                            .unwrap_or_else(|| PathBreakdown::unreachable(&ctx.walk_routes));
                        let trip = filler.report(m);
                        for d in draw as usize + 1..=dpm {
                            rows.push(ExpandedRow {
                                to: j as u32,
                                departure,
                                draw: d as u32,
                                trip: trip.clone(),
                            });
                        }
                    }
                }
                Ok(())
            },
        )?;
        Ok(rows)
    })
    .map(|rows| ExpandedMatrix {
        rows,
        destinations: destinations.len(),
    })
}

/// The service date and departure of an arrival search: the departure is
/// `max_trip_duration` before the arrival time, and the search covers the
/// window `[departure, arrival)` minute by minute.
/// Returns `(yyyymmdd, seconds after midnight)`; an earlier day when the
/// window starts before midnight. Daylight-saving shifts are not modelled.
/// An error when `date` is not a calendar date (see
/// [`validate_date`]), `max_trip_duration` is under 1 minute or the
/// departure falls before year 1.
pub fn arrival_departure(
    date: u32,
    arrival_time: i32,
    max_trip_duration: i32,
) -> Result<(u32, i32), RouteError> {
    validate_date(date)?;
    if max_trip_duration < 1 {
        return Err(RouteError::Invalid(format!(
            "max_trip_duration must be at least 1, got {max_trip_duration}"
        )));
    }
    let t = i64::from(arrival_time) - i64::from(max_trip_duration) * 60;
    if t >= 0 {
        return Ok((date, t as i32));
    }
    let days = t.div_euclid(86_400);
    let date = civil_from_days(days_from_civil(date) + days)
        .ok_or_else(|| format!("max_trip_duration {max_trip_duration} min reaches before year 1"))
        .map_err(RouteError::Invalid)?;
    Ok((date, t.rem_euclid(86_400) as i32))
}

/// The work of [`crate::arrival_travel_time_matrix`].
pub(crate) fn arrival_travel_time_matrix(
    net: &StreetNetwork,
    layer: &TransitLayer,
    data: &TransitData,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    p: &TransitParams,
) -> Result<ExpandedMatrix, RouteError> {
    if p.time_window != p.max_trip_duration {
        return Err(RouteError::Invalid(
            "an arrival search needs time_window = max_trip_duration".into(),
        ));
    }
    let ctx = Context::new(net, layer, data, destinations, p)?;
    let dpm = ctx.draws_per_minute;
    let m = p.max_trip_duration;
    let arrival = p.departure_time + m * 60;
    // Arrival of a record leaving at `dep`: `dep + Math.round(totalTime * 60)`
    // (in i64: a long walk-only total plus a late departure can pass i32).
    let arrival = i64::from(arrival);
    let arrives =
        |dep: i32, pb: &PathBreakdown| i64::from(dep) + java_round(pb.total * 60.0) as i64;
    per_origin(origins, p.n_threads, &p.cancel, |lat, lon, scratch| {
        let mut rows = Vec::new();
        ctx.origin_paths(
            lat,
            lon,
            scratch,
            |_| true,
            |j, dp| {
                if dp.is_empty() {
                    return Ok(());
                }
                for k in (0..p.time_window as usize).rev() {
                    let departure = p.departure_time + 60 * k as i32;
                    let mut count = 0;
                    for pb in dp.minute(k)? {
                        count += 1;
                        if arrives(departure, pb) <= arrival {
                            rows.push(ExpandedRow {
                                to: j as u32,
                                departure,
                                draw: count,
                                trip: pb.report(m),
                            });
                            return Ok(());
                        }
                    }
                    if (count as usize) < dpm {
                        if let Some(pb) = dp.walk().first() {
                            if arrives(departure, pb) <= arrival {
                                rows.push(ExpandedRow {
                                    to: j as u32,
                                    departure,
                                    draw: 1,
                                    trip: pb.report(m),
                                });
                                return Ok(());
                            }
                        }
                    }
                }
                Ok(())
            },
        )?;
        Ok(rows)
    })
    .map(|rows| ExpandedMatrix {
        rows,
        destinations: destinations.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_destination_stops_the_current_origin() {
        let graph = crate::test_support::transfer_network();
        let (original, data) = graph.transit_parts().unwrap();
        let point = (38.9, -77.05);
        for linked_stops in [false, true] {
            let mut layer = original.clone();
            if !linked_stops {
                layer.stop_vertex.fill(-1);
            }
            for len in [5, 1] {
                let p = TransitParams {
                    date: 20260715,
                    departure_time: 28_500,
                    time_window: 1,
                    ..Default::default()
                };
                let ctx =
                    Context::new(graph.street(), &layer, data, &vec![point; len], &p).unwrap();
                let mut scratch = OriginScratch::default();
                let mut destinations = Vec::new();
                let result = ctx.origin_paths(
                    point.0,
                    point.1,
                    &mut scratch,
                    |_| true,
                    |j, _| {
                        destinations.push(j);
                        p.cancel.cancel();
                        Ok(())
                    },
                );
                assert_eq!(!scratch.access.stops.is_empty(), linked_stops);
                assert_eq!(destinations, [0]);
                assert_eq!(result, Err(RouteError::Cancelled));
            }
        }
    }

    #[test]
    fn cancelled_origin_is_distinct_from_an_unlinked_origin_or_an_invalid_record() {
        let graph = crate::test_support::transfer_network();
        let p = TransitParams {
            date: 20260715,
            departure_time: 28_500,
            time_window: 1,
            ..Default::default()
        };
        let (layer, data) = graph.transit_parts().unwrap();
        let (lat, lon) = (38.9, -77.05);
        let ctx = Context::new(graph.street(), layer, data, &[(lat, lon)], &p).unwrap();
        let mut scratch = OriginScratch::default();
        let mut run = |x, y| {
            ctx.origin_paths(
                x,
                y,
                &mut scratch,
                |_| true,
                |_, _| Err("invalid record".into()),
            )
        };
        assert_eq!(run(0., 0.), Ok(false));
        assert_eq!(
            run(lat, lon),
            Err(RouteError::Invalid("invalid record".into()))
        );
        p.cancel.cancel();
        assert_eq!(run(lat, lon), Err(RouteError::Cancelled));
        assert_eq!(run(0., 0.), Err(RouteError::Cancelled));
    }
}
