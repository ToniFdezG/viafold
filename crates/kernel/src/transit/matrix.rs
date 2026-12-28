// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Public-transport travel-time matrices (`travel_time_matrix()` with
//! public transport in `mode`): access by the street mode (carried on
//! on foot after a bicycle or car), RAPTOR over the departure window on the
//! patterns of the chosen transit modes, egress by `mode_egress`,
//! percentiles over the iterations (R5 `TravelTimeComputer`,
//! `PerTargetPropagater`, `TravelTimeReducer`).

use super::egress::{mode_egress_tables, Targets};
use super::mcraptor::{self, Dominance, DrawOut, McRaptor, McRequest};
use super::raptor::{self, Filtered, RaptorRequest, StopTimes, TransitMode, UNREACHED};
use super::walk;
use super::TransitLayer;
use crate::fares::{FareCalculator, FareStructure};
use crate::isochrone::linkage::{grid_links, Links};
use crate::shared::Shared;

use crate::street::link::{find_split, link_points};
use crate::street::router::{
    access_search_from, check_speed, worker_threads, Mode, ModeGraph, Search,
};
use crate::street::StreetNetwork;
use crate::{CancelToken, RouteError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Public transport routing parameters (modes, access, egress and transfers),
/// with a default for everything but the date and departure time, which
/// have none. Fill it in by changing the fields of [`TransitParams::default()`]:
///
/// ```
/// let mut p = viafold_kernel::TransitParams::default();
/// p.date = 20190513; // a Monday
/// p.departure_time = 14 * 3600; // 14:00
/// p.percentiles = vec![25, 50, 75];
/// assert!(p.validate().is_ok());
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct TransitParams {
    /// Service date `yyyymmdd`; it must be a real calendar date. The
    /// default, 0, is a placeholder that [`TransitParams::validate`]
    /// rejects: there is no default date.
    pub date: u32,
    /// Departure, seconds after midnight of `date` (up to 7 days; the
    /// default 0 is midnight).
    pub departure_time: i32,
    /// Departure window in minutes: a search departs at every minute of
    /// `[departure_time, departure_time + time_window)` (default 10).
    pub time_window: i32,
    /// Travel-time percentiles: 1 to 5 values in 1..=99 (see
    /// [`validate_percentiles`]). Any order and repeats are accepted; the
    /// results list them in ascending order, a repeated value once per
    /// occurrence (they are sorted before the
    /// search). The expanded and arrival matrices do not
    /// use them but check them all the same, so keep the default there.
    pub percentiles: Vec<i32>,
    /// Longest walk in minutes at each end of a trip and in each transfer
    /// (default 120). The packages' `max_walk_time`, whose `Inf` is
    /// `max_trip_duration` here.
    pub max_walk_time: i32,
    /// Trip limit in whole minutes (default 120).
    pub max_trip_duration: i32,
    /// Walking speed, km/h (default 3.6).
    pub walk_speed: f64,
    /// The street mode that reaches public transport, which is also the
    /// mode of the trip without it: the street mode next to the transit
    /// modes in the packages' `mode` (default [`Mode::Walk`]). By bicycle or car the
    /// search goes on on foot from wherever the vehicle got, within the
    /// same time limit, so that stops in
    /// pedestrian-only areas are reached too; the trip without public
    /// transport keeps those walking ends as well.
    pub mode: Mode,
    /// The street mode from public transport to the destinations, the
    /// packages' `mode_egress` (default [`Mode::Walk`]). By bicycle or car
    /// every stop is linked again by that mode and searched up to 5 km by bicycle,
    /// or below 30 minutes by car, at default speeds and any level of
    /// traffic stress; the egress then must stay below `max_bike_time` or
    /// `max_car_time`, at `bike_speed` by bicycle.
    pub egress_mode: Mode,
    /// Cycling speed, km/h (default 12), for bicycle access and egress.
    pub bike_speed: f64,
    /// Highest level of traffic stress a cyclist rides on, 1 to 4 (default
    /// 2), for bicycle access and the direct bicycle trip, the parts of the
    /// streets at the origin and the destination included (bicycle egress
    /// ignores it, see `egress_mode`).
    pub max_lts: i32,
    /// Longest bicycle access in minutes, the walk after it included, and
    /// longest bicycle egress (default 120). The packages' `max_bike_time`,
    /// whose `Inf` is `max_trip_duration` here.
    pub max_bike_time: i32,
    /// Longest car access in minutes, the walk after it included, and
    /// longest car egress (default 120). The packages' `max_car_time`, whose
    /// `Inf` is `max_trip_duration` here.
    pub max_car_time: i32,
    /// Most vehicles boarded in one trip (default 3).
    pub max_rides: usize,
    /// The public transport modes to ride, the transit modes in the
    /// packages' `mode` (default: all of them, `"TRANSIT"`). Routes of other modes
    /// are left out of the search; it must not be empty.
    pub transit_modes: Vec<TransitMode>,
    /// Intersect allowed transit modes with this feed-specific route selection.
    pub routes: Option<crate::RouteSelection>,
    /// Monte Carlo draws per departure minute for frequency-based routes
    /// (default 5).
    pub draws_per_minute: i32,
    /// Seed of the Monte Carlo draws: with the same seed the results are
    /// the same. `None` (the default) seeds
    /// from the clock, so frequency-based results vary from
    /// call to call (on WebAssembly, which has no clock, from a counter:
    /// they vary from call to call but repeat from one run of the program
    /// to the next).
    pub seed: Option<i32>,
    /// Worker threads; 0 means all cores, and more than the cores
    /// available run as many as there are cores.
    pub n_threads: usize,
    /// Stops the computation when cancelled, from any thread, through a
    /// clone of it (see [`CancelToken`]); the default is a fresh token,
    /// which nothing cancels unless a clone of it is kept.
    pub cancel: CancelToken,
    /// The fare structure (default `None`): with one, public transport
    /// is routed with the multi-criteria router
    /// (McRAPTOR) over `time_window x draws_per_minute` sampled departure
    /// times instead of RAPTOR at every minute, keeping per stop the
    /// fastest trip within `max_fare`. The structure must cover every
    /// route of the network ([`FareStructure::validate_for`]). A
    /// frequency-based trip (GTFS `frequencies.txt`) is boarded at its
    /// first vehicle after the traveller is ready, in whichever of its
    /// periods that falls, with the vehicles of each period placed by the
    /// draw's random offset as without fares.
    pub fare_structure: Option<Arc<FareStructure>>,
    /// The highest fare of a trip (default infinity: no limit), in the currency of
    /// the fare structure, read as a 32-bit float; a finite value needs a
    /// `fare_structure`.
    pub max_fare: f64,
    /// Car speeds and levels of traffic stress changed for this call
    /// (the packages' `new_carspeeds`, `carspeed_scale`, `new_lts`); the default
    /// changes nothing. It changes the street search from the
    /// origins (access and direct trips) but not the egress from the stops.
    pub scenario: crate::Scenario,
}

impl TransitParams {
    /// Check the parameters before routing: the percentiles (see
    /// [`validate_percentiles`]); counts that are positive and fit 32-bit
    /// integers; a walk speed of at least 1 mm/s; and what keeps the
    /// arithmetic in 32-bit seconds: minutes times 60 must fit, and so must the
    /// departure plus the window plus `max_trip_duration`, the latest clock
    /// time a search can hold. A departure is at most 7 days after
    /// midnight of the service day. Every public transport function calls
    /// it first; [`RouteError::Invalid`] says what is wrong.
    pub fn validate(&self) -> Result<(), RouteError> {
        self.check().map_err(RouteError::Invalid)
    }

    /// [`TransitParams::validate`] with the message alone.
    pub(crate) fn check(&self) -> Result<(), String> {
        check_date(self.date)?;
        check_percentiles(&self.percentiles)?;
        let check_in = |name: &str, v: i64, lo: i64, hi: i64, unit: &str| {
            if (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(format!("{name} must be from {lo} to {hi}{unit}, got {v}"))
            }
        };
        let check = |name: &str, v: i64, lo: i64, hi: i64| check_in(name, v, lo, hi, "");
        let int_max = i64::from(i32::MAX);
        let max_minutes = int_max / 60;
        check_in(
            "departure_time",
            self.departure_time.into(),
            0,
            7 * 86_400,
            " seconds",
        )?;
        check_in(
            "time_window",
            self.time_window.into(),
            1,
            int_max,
            " minutes",
        )?;
        check("draws_per_minute", self.draws_per_minute.into(), 1, int_max)?;
        // R5 receives `time_window * draws_per_minute` as an `int`
        let draws = i64::from(self.time_window) * i64::from(self.draws_per_minute);
        if draws > int_max {
            return Err(format!(
                "time_window x draws_per_minute ({} x {} = {draws} Monte Carlo draws) must be \
                 at most {int_max}",
                self.time_window, self.draws_per_minute
            ));
        }
        // max_trip_duration first: the packages pass max_walk_time = Inf
        // as max_trip_duration, so a value too large is reported under the
        // name the user set
        let mins = " minutes";
        check_in(
            "max_trip_duration",
            self.max_trip_duration.into(),
            1,
            max_minutes,
            mins,
        )?;
        check_in(
            "max_walk_time",
            self.max_walk_time.into(),
            1,
            max_minutes,
            mins,
        )?;
        check_in(
            "max_bike_time",
            self.max_bike_time.into(),
            1,
            max_minutes,
            mins,
        )?;
        check_in(
            "max_car_time",
            self.max_car_time.into(),
            1,
            max_minutes,
            mins,
        )?;
        let last_clock = i64::from(self.departure_time)
            + 60 * (i64::from(self.time_window) + i64::from(self.max_trip_duration));
        if last_clock > int_max {
            return Err(format!(
                "time_window + max_trip_duration ({} + {} min) after a departure at {} s must \
                 end within {int_max} s (about 68 years); reduce time_window or \
                 max_trip_duration",
                self.time_window, self.max_trip_duration, self.departure_time
            ));
        }
        check(
            "max_rides",
            i64::try_from(self.max_rides).unwrap_or(i64::MAX),
            1,
            int_max,
        )?;
        check_speed("walk_speed", self.walk_speed)?;
        check_speed("bike_speed", self.bike_speed)?;
        // 1 to 4 (R5 treats anything else as 4)
        if !(1..=4).contains(&self.max_lts) {
            return Err(format!(
                "max_lts must be from 1 to 4 (the highest level of traffic stress), got {}",
                self.max_lts
            ));
        }
        if self.transit_modes.is_empty() {
            return Err("transit_modes must hold at least one public transport mode".into());
        }
        check_max_fare(self.max_fare, self.fare_structure.is_some())?;
        self.scenario.check()
    }
}

/// `max_fare` must be a number >= 0, finite only with a fare structure.
pub(crate) fn check_max_fare(max_fare: f64, fares: bool) -> Result<(), String> {
    if max_fare.is_nan() || max_fare < 0.0 {
        return Err(format!("max_fare must be a number >= 0, got {max_fare}"));
    }
    if max_fare.is_finite() && !fares {
        return Err(format!(
            "max_fare requires a fare_structure: max_fare is {max_fare} but there is no \
             fare_structure, so no fares are calculated and the limit would be ignored"
        ));
    }
    Ok(())
}

/// R5's `request.maxFare`: `Math.round(maxFare * 100.0f)` of `max_fare` as
/// a Java `float`, `Integer.MAX_VALUE` for an infinite `max_fare`.
pub(crate) fn max_fare_cents(max_fare: f64) -> i32 {
    let f = if max_fare.is_finite() {
        max_fare as f32
    } else {
        i32::MAX as f32
    };
    (f64::from(f * 100.0f32) + 0.5).floor() as i32
}

/// What the fare path of a query needs: the calculator, the patterns
/// McRAPTOR may ride and the services running on the date.
pub(crate) struct FareSetup {
    pub(crate) calc: FareCalculator,
    pub(crate) allowed: Vec<bool>,
    pub(crate) active: Vec<bool>,
    pub(crate) schedules: mcraptor::Schedules,
}

impl FareSetup {
    pub(crate) fn new(
        fs: &FareStructure,
        layer: &TransitLayer,
        active: Vec<bool>,
        allowed: Vec<bool>,
    ) -> Result<Self, RouteError> {
        let calc = FareCalculator::new(fs, layer)?;
        Ok(FareSetup {
            calc,
            schedules: mcraptor::Schedules::new(layer, &allowed, &active),
            allowed,
            active,
        })
    }
}

impl Default for TransitParams {
    fn default() -> Self {
        TransitParams {
            date: 0,
            departure_time: 0,
            time_window: 10,
            percentiles: vec![50],
            max_walk_time: 120,
            max_trip_duration: 120,
            walk_speed: 3.6,
            mode: Mode::Walk,
            egress_mode: Mode::Walk,
            bike_speed: 12.0,
            max_lts: 2,
            max_bike_time: 120,
            max_car_time: 120,
            max_rides: 3,
            transit_modes: TransitMode::ALL.to_vec(),
            routes: None,
            draws_per_minute: 5,
            seed: None,
            n_threads: 0,
            cancel: CancelToken::default(),
            fare_structure: None,
            max_fare: f64::INFINITY,
            scenario: crate::Scenario::default(),
        }
    }
}

/// `AnalysisWorkerTask.MAX_PERCENTILES`.
pub const MAX_PERCENTILES: usize = 5;

/// Check travel-time percentiles: 1 to 5 of them, each in
/// 1..=99, in any
/// order and with repeats (the results sort them). Street
/// modes have one travel time, reported for every percentile; they take
/// the same check, so that an empty list is an error there too.
pub fn validate_percentiles(percentiles: &[i32]) -> Result<(), RouteError> {
    check_percentiles(percentiles).map_err(RouteError::Invalid)
}

/// [`validate_percentiles`] with the message alone.
pub(crate) fn check_percentiles(percentiles: &[i32]) -> Result<(), String> {
    if percentiles.is_empty() || percentiles.len() > MAX_PERCENTILES {
        return Err(format!(
            "between 1 and {MAX_PERCENTILES} percentiles are allowed, got {}",
            percentiles.len()
        ));
    }
    if let Some(p) = percentiles.iter().find(|p| !(1..=99).contains(*p)) {
        return Err(format!("percentiles must be in 1..=99, got {p}"));
    }
    Ok(())
}

/// Days in month `m` (1-12) of year `y`, proleptic Gregorian calendar.
fn days_in_month(y: i64, m: i64) -> i64 {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Check that `yyyymmdd` is a real calendar date (Gregorian, years 1 to
/// 9999): `20190513` passes, `20190230`, `20191301` and `0` do not. The
/// service calendar is looked up by this date, so a date that does not
/// exist would silently match no service.
pub fn validate_date(date: u32) -> Result<(), RouteError> {
    check_date(date).map_err(RouteError::Invalid)
}

/// [`validate_date`] with the message alone.
pub(crate) fn check_date(date: u32) -> Result<(), String> {
    let (y, m, d) = (
        i64::from(date / 10000),
        i64::from((date / 100) % 100),
        i64::from(date % 100),
    );
    if (1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m) {
        Ok(())
    } else {
        Err(format!(
            "date must be a calendar date written yyyymmdd, got {date}"
        ))
    }
}

/// Days since 1970-01-01 of a valid `yyyymmdd` (Howard Hinnant's
/// `days_from_civil`).
pub(crate) fn days_from_civil(date: u32) -> i64 {
    let (y, m, d) = (
        i64::from(date / 10000),
        i64::from((date / 100) % 100),
        i64::from(date % 100),
    );
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The `yyyymmdd` of a day count since 1970-01-01 (`civil_from_days`), or
/// `None` outside years 1 to 9999.
pub(crate) fn civil_from_days(days: i64) -> Option<u32> {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    if !(1..=9999).contains(&y) {
        return None;
    }
    u32::try_from(y * 10000 + m * 100 + d).ok()
}

/// Day of week of `yyyymmdd`, 0 = Monday.
pub fn weekday(date: u32) -> usize {
    // 1970-01-01 is a Thursday
    ((days_from_civil(date) + 3).rem_euclid(7)) as usize
}

type Alternate = Arc<std::sync::Mutex<Option<(i32, Shared<walk::TransferRows>)>>>;

/// Transfer lists and a graph-local, bounded last-mile index.
#[derive(Debug, Clone)]
pub struct TransitData {
    pub(crate) transfers: Shared<walk::TransferRows>,
    pub(crate) timed_origins: Shared<Vec<bool>>,
    alternate: Option<Alternate>,
    pub(crate) last_mile: Arc<super::last_mile::LastMile>,
}

impl TransitData {
    /// Recalculate only rows that could reach a station pathway. Keep
    /// the static reference table and at most one alternate walking speed.
    pub(crate) fn at_speed(
        &self,
        net: &StreetNetwork,
        layer: &TransitLayer,
        kmh: f64,
    ) -> Option<Self> {
        let alternate = self.alternate.as_ref()?;
        let speed = (((kmh * 5.0 / 18.0) as f32) * 1000.) as i32;
        if speed <= 0 || speed == 1000 {
            return None;
        }
        let mut slot = alternate.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|(s, _)| *s != speed) {
            let rows = walk::transfer_costs(
                layer,
                &layer.patterns_for_stop,
                net,
                speed,
                Some((&self.transfers, &self.timed_origins)),
            )
            .0;
            *slot = Some((speed, rows.into()));
        }
        let mut next = self.clone();
        next.transfers = slot.as_ref()?.1.clone();
        Some(next)
    }

    pub fn new(net: &StreetNetwork, layer: &TransitLayer) -> Self {
        let transfers = walk::find_transfers_on(layer, &layer.patterns_for_stop, net);
        Self::with_transfers(net, layer, transfers)
    }
    pub(crate) fn with_transfers(
        net: &StreetNetwork,
        layer: &TransitLayer,
        (transfers, timed): (walk::TransferRows, Vec<bool>),
    ) -> Self {
        Self {
            transfers: transfers.into(),
            alternate: timed.iter().any(|&v| v).then(Alternate::default),
            timed_origins: timed.into(),
            last_mile: Arc::new(super::last_mile::LastMile::new(net, layer)),
        }
    }
}

/// The egress time in seconds of an egress cost, or `None` at or beyond
/// the egress mode's limit (`PerTargetPropagater.propagateTransit`): the
/// cost is millimetres walked or cycled, at `(int)(speed * 1000)` mm/s, or
/// seconds driven; the limit is `max_walk_time`, `max_bike_time` or
/// `max_car_time`.
pub(crate) fn egress_seconds(p: &TransitParams) -> impl Fn(i32) -> Option<i32> + Sync {
    let mms = |kmh: f64| (((kmh * 5.0 / 18.0) as f32) * 1000.0f32) as i32;
    let (speed, limit) = match p.egress_mode {
        Mode::Walk => (mms(p.walk_speed), p.max_walk_time),
        Mode::Bicycle => (mms(p.bike_speed), p.max_bike_time),
        Mode::Car => (1, p.max_car_time),
    };
    let limit = limit * 60;
    move |cost: i32| Some(cost / speed).filter(|&e| e < limit)
}

/// Percentile index into `n` sorted values (R5: `ceil(p / 100 * n) - 1`).
pub(crate) fn percentile_index(p: i32, n: usize) -> usize {
    ((f64::from(p) / 100.0 * n as f64).ceil() as i64 - 1).max(0) as usize
}

/// Everything a transit query needs that does not depend on the origin:
/// the request in R5's units, the filtered patterns, the destination
/// linkage and egress tables. Shared by the travel-time matrix and
/// accessibility (R5 `TravelTimeComputer` up to the reducer).
pub(crate) struct Query<'a> {
    net: &'a StreetNetwork,
    /// The scenario's network, which the access and direct searches run on
    /// (`None`: they run on `net`).
    scen: Option<StreetNetwork>,
    layer: &'a TransitLayer,
    data: &'a TransitData,
    p: &'a TransitParams,
    filtered: Filtered,
    /// The access and direct street search.
    access: Access,
    /// Links of the destinations by the access mode, for the direct times
    /// (kept with the network for a grid's cells).
    dest_splits: Links,
    /// Per destination, `(stop, egress walk seconds)` for the stops within
    /// the egress walk limit, in increasing stop order.
    egress: Vec<Vec<(u32, i32)>>,
    /// For walk grids the schedule is settled before any tree is built.
    walk_grid: Option<(crate::WebMercatorGrid, Links)>,
    /// `max_trip_duration` in seconds.
    max_t: i32,
    /// `(int)(walkSpeed * 1000)`, mm/s.
    walk_mms: i32,
    /// With a fare structure, McRAPTOR's setup.
    fares: Option<FareSetup>,
    /// `request.maxFare`, cents.
    max_fare: i32,
    /// `(double) (walkSpeed * 1000)`, McRAPTOR's walking speed.
    walk_mms_f: f64,
}

/// The street search from an origin of a public transport query (R5
/// `TravelTimeComputer`, part I): by the access mode within its time
/// limit, carried on on foot after a bicycle or car (`keepRoutingOnFoot`).
/// It gives the access times to the stops and the direct times to the
/// destinations.
pub(crate) struct Access {
    /// Walking needs only the speed. Other modes require per-edge states
    /// and a second graph to continue the search on foot.
    vehicle: Option<(ModeGraph, ModeGraph)>,
    walk_speed: f32,
    /// `min(max_trip_duration, the access mode's own limit)` in seconds
    /// (`ProfileRequest.getMaxTimeSeconds`).
    pub(crate) limit: i32,
}

#[derive(Default)]
pub(super) struct AccessScratch {
    walk: Option<walk::WalkScratch>,
    vehicle: Option<Search>,
}

impl Access {
    pub(crate) fn new(net: &StreetNetwork, p: &TransitParams) -> Self {
        let graph = |mode| ModeGraph::with_speeds(net, mode, p.walk_speed, p.bike_speed, p.max_lts);
        let mode_limit = match p.mode {
            Mode::Walk => p.max_walk_time,
            Mode::Bicycle => p.max_bike_time,
            Mode::Car => p.max_car_time,
        };
        Access {
            vehicle: (p.mode != Mode::Walk).then(|| (graph(p.mode), graph(Mode::Walk))),
            walk_speed: (p.walk_speed * 5.0 / 18.0) as f32,
            limit: p.max_trip_duration.min(mode_limit) * 60,
        }
    }

    /// The street mode of the access and of the direct trip.
    pub(crate) fn mode(&self) -> Mode {
        self.vehicle
            .as_ref()
            .map_or(Mode::Walk, |(graph, _)| graph.mode())
    }

    /// Search from `(lat, lon)`: afterwards `access` holds `(stop, seconds)`
    /// of the stops reached, in stop order, and `direct` the direct time to
    /// each destination of `dest_splits` (`UNREACHED` where unreachable).
    /// `false`, with neither filled in, when the origin cannot be linked to
    /// the streets by the access mode.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn search(
        &self,
        net: &StreetNetwork,
        layer: &TransitLayer,
        (lat, lon): (f64, f64),
        dest_splits: &[Option<crate::street::link::Split>],
        split: &mut Vec<u32>,
        search: &mut AccessScratch,
        direct: &mut Vec<i32>,
        access: &mut Vec<(u32, i32)>,
    ) -> bool {
        let Some(origin) = find_split(net, lat, lon, self.mode(), split) else {
            return false;
        };
        access.clear();
        if let Some((graph, foot)) = &self.vehicle {
            let search = search.vehicle.get_or_insert_with(|| Search::new(net));
            access_search_from(
                net,
                graph,
                Some(foot),
                &origin,
                dest_splits,
                self.limit,
                search,
                direct,
            );
            let vertex_time = search.vertex_time();
            self.collect(layer, access, |v| vertex_time[v as usize]);
        } else {
            let walk = search
                .walk
                .get_or_insert_with(|| walk::WalkScratch::new(net));
            walk.access(
                net,
                &origin,
                dest_splits,
                self.walk_speed,
                self.limit,
                direct,
            );
            self.collect(layer, access, |v| walk.distance(v));
        }
        true
    }

    fn collect(
        &self,
        layer: &TransitLayer,
        access: &mut Vec<(u32, i32)>,
        time: impl Fn(u32) -> i32,
    ) {
        access.extend(layer.stop_vertex.iter().enumerate().filter_map(|(s, &v)| {
            if v < 0 {
                return None;
            }
            let t = time(v as u32);
            (t < self.limit).then_some((s as u32, t))
        }));
    }
}

/// The destinations of a [`Query`].
#[derive(Clone, Copy)]
enum Dests<'p> {
    Points(&'p [(f64, f64)]),
    /// The cells of a grid, whose egress tables R5 builds from the cells
    /// each stop's envelope overlaps.
    Grid(&'p crate::WebMercatorGrid),
}

/// Per-thread buffers reused across origins.
#[derive(Default)]
pub(crate) struct Scratch {
    split: Vec<u32>,
    times: Vec<i32>,
    search: AccessScratch,
    direct: Vec<i32>,
    access: Vec<(u32, i32)>,
    stop_times: StopTimes,
}

impl<'a> Query<'a> {
    pub(crate) fn new(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        destinations: &[(f64, f64)],
        p: &'a TransitParams,
    ) -> Result<Self, RouteError> {
        Self::build(net, layer, data, Dests::Points(destinations), p)
    }

    /// [`Query::new`] to the cells of a grid, whose egress tables R5 builds
    /// from the cells each stop's envelope overlaps.
    pub(crate) fn new_grid(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        grid: &crate::WebMercatorGrid,
        p: &'a TransitParams,
    ) -> Result<Self, RouteError> {
        Self::build(net, layer, data, Dests::Grid(grid), p)
    }

    fn build(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        destinations: Dests<'_>,
        p: &'a TransitParams,
    ) -> Result<Self, RouteError> {
        p.check().map_err(RouteError::Invalid)?;
        // RAPTOR keeps iterations x stops durations per origin; their byte
        // count must be a valid allocation size
        let per_minute = if layer.has_frequencies {
            p.draws_per_minute as u64
        } else {
            1
        };
        let cells = p.time_window as u64 * per_minute * layer.stop_ids.len() as u64;
        if cells > isize::MAX as u64 / 4 {
            return Err(RouteError::Invalid(format!(
                "time_window x draws_per_minute x stops ({cells}) is too large to allocate"
            )));
        }
        let active = layer.active_services(p.date, weekday(p.date));
        let allowed = layer
            .allowed_patterns(&active, &p.transit_modes, p.routes.as_ref())
            .map_err(RouteError::Invalid)?;
        let mut filtered = Filtered::new(layer, &active, &allowed).map_err(RouteError::Invalid)?;
        if layer.has_frequencies {
            filtered.restrict_window(
                layer,
                p.departure_time,
                p.time_window,
                p.max_trip_duration * 60,
            );
        }
        let walk_speed = (p.walk_speed * 5.0 / 18.0) as f32;
        let link = |mode| -> Result<Links, RouteError> {
            Ok(match destinations {
                Dests::Points(points) => Arc::new(
                    link_points(
                        net,
                        points.len(),
                        |j| points[j],
                        mode,
                        p.n_threads,
                        &p.cancel,
                    )
                    .ok_or(RouteError::Cancelled)?,
                ),
                Dests::Grid(g) => grid_links(net, g, mode, p.n_threads, &p.cancel)?,
            })
        };
        // the destinations by the egress mode (walking) and, for the
        // direct times, by the access mode
        let egress_splits = link(p.egress_mode)?;
        let dest_splits = if p.mode == p.egress_mode {
            egress_splits.clone()
        } else {
            link(p.mode)?
        };
        let walk_mms = (walk_speed * 1000.0f32) as i32;
        // PerTargetPropagater: egress seconds from the cost (mm at the
        // mode's speed, or seconds by car), stops at or beyond the mode's
        // egress limit skipped.
        let seconds = egress_seconds(p);
        let mut walk_grid = None;
        let egress = match (p.egress_mode, destinations) {
            (Mode::Walk, Dests::Points(points)) => data
                .last_mile
                .tables(
                    net,
                    points,
                    &egress_splits,
                    p.n_threads,
                    (walk_mms.saturating_mul(p.max_walk_time * 60), walk_mms),
                    &p.cancel,
                )
                .ok_or(RouteError::Cancelled)?
                .into_iter()
                .map(|table| {
                    table
                        .into_iter()
                        .filter_map(|(stop, mm)| Some((stop, seconds(mm)?)))
                        .collect()
                })
                .collect(),
            (Mode::Walk, Dests::Grid(g)) => {
                walk_grid = Some((*g, egress_splits));
                Vec::new()
            }
            (mode, dests) => {
                let targets = match dests {
                    Dests::Points(points) => Targets::Points(points),
                    Dests::Grid(g) => Targets::Grid(g),
                };
                mode_egress_tables(
                    net,
                    layer,
                    mode,
                    targets,
                    &egress_splits,
                    p.n_threads,
                    &p.cancel,
                )
                .ok_or(RouteError::Cancelled)?
                .into_iter()
                .map(|table| {
                    table
                        .into_iter()
                        .filter_map(|(stop, c)| Some((stop, seconds(c)?)))
                        .collect()
                })
                .collect()
            }
        };
        let fares = match &p.fare_structure {
            Some(fs) => Some(FareSetup::new(fs, layer, active, allowed)?),
            None => None,
        };
        let scen =
            crate::street::scenario::scenario_network(net, &p.scenario, p.mode == Mode::Car)?;
        let access = Access::new(scen.as_ref().unwrap_or(net), p);
        Ok(Query {
            net,
            scen,
            layer,
            data,
            p,
            filtered,
            access,
            dest_splits,
            egress,
            walk_grid,
            max_t: p.max_trip_duration * 60,
            walk_mms,
            fares,
            max_fare: max_fare_cents(p.max_fare),
            walk_mms_f: f64::from(walk_speed * 1000.0f32),
        })
    }

    /// Route from one origin and hand each destination's travel times in
    /// seconds to `per_destination(j, times)`, destinations in order: one
    /// value per RAPTOR iteration, or a single (unvarying) value when no
    /// stop was reached on foot, `UNREACHED` where unreachable. The slice
    /// may be reordered by the callee. Returns `false`, without calling it,
    /// when the origin cannot be linked to the street network (R5 then
    /// records nothing for the origin).
    pub(crate) fn route_origin(
        &self,
        origin: (f64, f64),
        scratch: &mut Scratch,
        per_destination: impl FnMut(usize, &mut [i32]),
    ) -> Result<bool, RouteError> {
        self.route_origin_fare(origin, scratch, self.max_fare, per_destination)
    }

    /// [`Query::route_origin`] with `request.maxFare` set to `max_fare`
    /// cents (`pareto_frontier()` routes once per fare cutoff).
    /// Errors are McRAPTOR's exceptions.
    pub(crate) fn route_origin_fare(
        &self,
        (lat, lon): (f64, f64),
        scratch: &mut Scratch,
        max_fare: i32,
        mut per_destination: impl FnMut(usize, &mut [i32]),
    ) -> Result<bool, RouteError> {
        let (net, layer, p) = (self.scen.as_ref().unwrap_or(self.net), self.layer, self.p);
        let Scratch {
            split,
            times: tt,
            search,
            direct,
            access,
            stop_times,
        } = scratch;
        // Street search: direct times and access to stops.
        if !self.access.search(
            net,
            layer,
            (lat, lon),
            &self.dest_splits,
            split,
            search,
            direct,
            access,
        ) {
            return Ok(false);
        }
        let transit = !access.is_empty();
        if let (true, Some(f)) = (transit, &self.fares) {
            // R5TravelTimeComputer with a fare calculator: McRAPTOR and
            // FareDominatingList, times collated per draw
            let req = McRequest {
                from_time: p.departure_time,
                to_time: p.departure_time + p.time_window * 60,
                max_trip_s: self.max_t,
                max_rides: p.max_rides,
                suboptimal_minutes: 0,
                max_fare,
                monte_carlo_draws: p.time_window * p.draws_per_minute,
                walk_mms: self.walk_mms_f,
                seed: p.seed,
                origin: (lat, lon),
            };
            let mut router = McRaptor::new(
                layer,
                &self.data.transfers,
                &f.allowed,
                &f.active,
                &f.schedules,
                &req,
                Dominance::Fare(&f.calc),
                None,
                McRaptor::departure_seed(p.seed, (lat, lon)),
            );
            stop_times.reset(layer.stop_ids.len(), req.monte_carlo_draws.max(0) as usize);
            let mut k = 0;
            router
                .route(access, &p.cancel, |_, out| {
                    if let DrawOut::Times(t) = out {
                        stop_times.set_iteration(k, t);
                        k += 1;
                    }
                })
                .map_err(RouteError::Invalid)?;
        } else if transit {
            let req = RaptorRequest {
                from_time: p.departure_time,
                time_window: p.time_window,
                max_rides: p.max_rides,
                max_duration: self.max_t,
                walk_mms: self.walk_mms,
                max_walk_min: p.max_walk_time,
                monte_carlo_draws: p.time_window * p.draws_per_minute,
                seed: p.seed,
                origin: (lat, lon),
            };
            raptor::route_stop_major(
                layer,
                &self.data.transfers,
                &self.filtered,
                access,
                &req,
                &p.cancel,
                stop_times,
            );
        }
        if let (true, Some((grid, splits))) = (transit, &self.walk_grid) {
            // Surface workers do not need street search labels while
            // propagating egress. Free their graph-sized buffers first.
            *search = AccessScratch::default();
            walk::GridPropagation {
                layer,
                net,
                grid,
                splits,
                times: stop_times,
                walk_mms: self.walk_mms,
                max_walk_s: p.max_walk_time * 60,
                max_trip_s: self.max_t,
                cancel: &p.cancel,
            }
            .run(direct, per_destination);
            return Ok(true);
        }
        let max_t = self.max_t;
        for (j, &d) in direct.iter().enumerate() {
            if p.cancel.is_cancelled() {
                // the caller discards the origin
                return Ok(true);
            }
            // PerTargetPropagater.propagate: start from the non-transit time,
            // improve it by vehicle arrival + egress walk. Only the least
            // candidate per iteration matters, so the order of the stops
            // does not.
            tt.clear();
            if !transit {
                tt.push(d);
            } else {
                tt.resize(stop_times.n_iterations(), d);
                // No candidate at or above `bound` can improve any
                // iteration: the smaller of max_trip_duration and the worst
                // time so far.
                let mut bound = max_t.min(d);
                for &(stop, e) in &self.egress[j] {
                    let stop = stop as usize;
                    // every iteration's candidate is at least the stop's
                    // least duration plus the egress walk
                    if stop_times.min(stop).saturating_add(e) >= bound {
                        continue;
                    }
                    let mut worst = 0;
                    for (t, &ts) in tt.iter_mut().zip(stop_times.get(stop)) {
                        // ts + e < max_t also means ts < max_t
                        let c = ts.saturating_add(e);
                        let c = if c < max_t { c } else { UNREACHED };
                        *t = (*t).min(c);
                        worst = worst.max(*t);
                    }
                    bound = max_t.min(worst);
                }
            }
            per_destination(j, tt);
        }
        Ok(true)
    }
}

/// Run `f(origin_index, scratch)` for every origin on `n_threads` threads
/// (0 = all cores; capped at the cores and the origins), results in origin
/// order; `Cancelled` when `cancel` is, and then the workers stop before
/// their next origin.
pub(crate) fn par_origins<T: Send>(
    n_threads: usize,
    n_origins: usize,
    cancel: &CancelToken,
    f: impl Fn(usize, &mut Scratch) -> T + Sync,
) -> Result<Vec<T>, RouteError> {
    let n_threads = worker_threads(n_threads, n_origins);
    let next = AtomicUsize::new(0);
    let chunks: Vec<Vec<(usize, T)>> = crate::sys::scoped(0..n_threads, |_| {
        let mut done = Vec::new();
        let mut scratch = Scratch::default();
        while !cancel.is_cancelled() {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n_origins {
                break;
            }
            done.push((i, f(i, &mut scratch)));
        }
        done
    });
    cancel.check()?;
    let mut slots: Vec<Option<T>> = (0..n_origins).map(|_| None).collect();
    for (i, r) in chunks.into_iter().flatten() {
        slots[i] = Some(r);
    }
    Ok(slots
        .into_iter()
        .map(|r| r.expect("every origin is routed"))
        .collect())
}

/// A public transport travel-time matrix: for each origin and destination,
/// whole minutes at each requested percentile, `None` where there is none.
/// A pair is reported (its lowest percentile is `Some`) when that
/// percentile is within `max_trip_duration`.
///
/// The percentiles are in ascending order, whatever the order of
/// [`TransitParams::percentiles`]; a repeated percentile
/// gets one value per occurrence (see [`validate_percentiles`]).
/// The values are held in one buffer, origin by origin, destination by
/// destination, percentile by percentile, which
/// [`into_vec`](TransitMatrix::into_vec) hands over without copying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitMatrix {
    n_origins: usize,
    n_destinations: usize,
    percentiles: Vec<i32>,
    /// `minutes[(origin * n_destinations + destination) * n_percentiles + k]`.
    minutes: Vec<Option<u32>>,
}

impl TransitMatrix {
    /// Number of origins.
    pub fn n_origins(&self) -> usize {
        self.n_origins
    }

    /// Number of destinations.
    pub fn n_destinations(&self) -> usize {
        self.n_destinations
    }

    /// The percentiles, ascending: the order of the values of each pair.
    pub fn percentiles(&self) -> &[i32] {
        &self.percentiles
    }

    /// Minutes from origin `origin` to destination `destination` at each
    /// percentile, in the order of [`percentiles`](TransitMatrix::percentiles).
    /// Panics when either index is out of range.
    pub fn get(&self, origin: usize, destination: usize) -> &[Option<u32>] {
        assert!(
            origin < self.n_origins && destination < self.n_destinations,
            "({origin}, {destination}) is outside a {} x {} matrix",
            self.n_origins,
            self.n_destinations
        );
        let np = self.percentiles.len();
        let k = (origin * self.n_destinations + destination) * np;
        &self.minutes[k..k + np]
    }

    /// The values from origin `origin`: destination by destination, one
    /// value per percentile each (`n_destinations * percentiles().len()`
    /// values). Panics when `origin` is out of range.
    pub fn row(&self, origin: usize) -> &[Option<u32>] {
        assert!(origin < self.n_origins, "origin {origin} out of range");
        let per = self.n_destinations * self.percentiles.len();
        &self.minutes[origin * per..(origin + 1) * per]
    }

    /// The rows in origin order, as [`row`](TransitMatrix::row) gives them.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[Option<u32>]> + '_ {
        (0..self.n_origins).map(move |i| self.row(i))
    }

    /// The whole matrix as one slice, in the order of
    /// [`into_vec`](TransitMatrix::into_vec).
    pub fn as_slice(&self) -> &[Option<u32>] {
        &self.minutes
    }

    /// The whole matrix as one vector, without copying: the value for
    /// `(origin, destination)` at the `k`-th percentile is at
    /// `(origin * n_destinations + destination) * percentiles().len() + k`.
    pub fn into_vec(self) -> Vec<Option<u32>> {
        self.minutes
    }
}

/// The work of [`crate::transit_travel_time_matrix`].
pub(crate) fn transit_travel_time_matrix(
    net: &StreetNetwork,
    layer: &TransitLayer,
    data: &TransitData,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    p: &TransitParams,
) -> Result<TransitMatrix, RouteError> {
    let q = Query::new(net, layer, data, destinations, p)?;
    let m = p.max_trip_duration;
    let mut percentiles = p.percentiles.clone();
    percentiles.sort_unstable();
    let nd = destinations.len();
    let np = percentiles.len();
    let rows = par_origins(p.n_threads, origins.len(), &p.cancel, |i, scratch| {
        let mut row = vec![None; nd * np];
        q.route_origin(origins[i], scratch, |j, tt| {
            // TravelTimeReducer.extractTravelTimePercentilesAndRecord
            tt.sort_unstable();
            let n = tt.len();
            for (slot, &pc) in row[j * np..(j + 1) * np].iter_mut().zip(&percentiles) {
                let t = tt[percentile_index(pc, n).min(n - 1)];
                if t != UNREACHED && t / 60 <= m {
                    *slot = Some((t / 60) as u32);
                }
            }
        })?;
        Ok::<_, RouteError>(row)
    })?;
    let mut minutes = Vec::with_capacity(origins.len() * nd * np);
    for row in rows {
        let row: Vec<Option<u32>> = row?;
        minutes.extend_from_slice(&row);
    }
    Ok(TransitMatrix {
        n_origins: origins.len(),
        n_destinations: nd,
        percentiles,
        minutes,
    })
}
