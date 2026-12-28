// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! The transit layer: stops, trip patterns and schedules loaded from GTFS
//! the way R5 7.6 (`TransitLayer.loadFromGtfs` over conveyal gtfs-lib) does,
//! and the linking of stops to the street network
//! (`StreetLayer.associateStops`).

use crate::gtfs::feed::{Feed, StopTime};
use crate::gtfs::zip::{Limits, ZipError};
use crate::gtfs::GtfsError;
use crate::shared::Shared;
use crate::street::geom::{haversine_m, java_int, FIXED_FACTOR};
use crate::street::{parkride, Mode, StreetNetwork};
use crate::transit::matrix::weekday;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The path and the bytes of a GTFS zip file on disk, for
/// [`TransitLayer::from_feeds`]; an error naming the file when it cannot
/// be read.
pub(crate) fn read_feed_file(
    path: &std::path::Path,
) -> Result<(std::path::PathBuf, Cow<'static, [u8]>), GtfsError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok((path.to_path_buf(), Cow::Owned(bytes))),
        Err(e) => Err(GtfsError::in_feed(path, GtfsError::Zip(ZipError::Io(e)))),
    }
}

/// One frequency entry of a trip: departures from the first stop every
/// `headway` seconds between `start` and `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrequencyEntry {
    pub start: i32,
    pub end: i32,
    pub headway: i32,
    /// GTFS `exact_times = 1`: the vehicles leave at `start`, `start +
    /// headway`, ... (before `end`) exactly. R5 ignores it, and so do all
    /// the functions but `trip_options()` and, on a network with
    /// frequency-based trips, `detailed_itineraries()`, which read it.
    pub exact: bool,
}

/// A trip's times at every stop of its pattern. Frequency trips hold
/// template times relative to their first departure. The first arrival
/// may be negative if a vehicle waits before its first departure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TripSchedule {
    pub trip_id: String,
    /// Original wheelchair_accessible code, zero for unspecified.
    pub wheelchair: u8,
    /// GTFS `direction_id` of the trip (0 or 1), `None` when blank or
    /// anything else. Reported, not routed on.
    pub direction_id: Option<u8>,
    /// GTFS `block_id` of the trip, `None` when blank. Reported
    /// (`transit_vehicles()`), not routed on.
    pub block_id: Option<String>,
    /// Empty when no destination is published.
    pub headsign: Option<String>,
    /// Compact source facts. Absent for trips with all times published
    /// and no conditional stops, otherwise one byte per call.
    pub(crate) evidence: Box<[u8]>,
    // Zero for ordinary 1..n calls. Otherwise a 1-based reference to
    // an interned sequence, shared by trips with identical numbering.
    pub(crate) sequence: u32,
    pub service: u32,
    pub arrivals: Vec<i32>,
    pub departures: Vec<i32>,
    /// Empty for a scheduled trip.
    pub frequencies: Vec<FrequencyEntry>,
}

impl TripSchedule {
    /// GTFS frequencies.txt starts the period at the first departure.
    /// Also used when reading older arrival-relative templates. Applying
    /// the transform twice leaves the second set of offsets unchanged.
    pub(super) fn frequency_offsets(
        arrivals: &mut [i32],
        departures: &mut [i32],
    ) -> Result<(), &'static str> {
        let base = departures
            .first()
            .copied()
            .ok_or("empty frequency template")?;
        if base == 0 {
            return Ok(());
        }
        for time in arrivals.iter_mut().chain(departures) {
            *time = time
                .checked_sub(base)
                .ok_or("frequency template offset overflow")?;
        }
        Ok(())
    }

    pub(crate) fn flags(&self, pos: usize) -> u8 {
        self.evidence.get(pos).copied().unwrap_or_default()
    }

    /// The requested event must have its own unqualified source clock
    /// and must not require special boarding or alighting arrangements.
    pub(crate) fn published(&self, pos: usize, departure: bool) -> bool {
        let mask = if departure {
            2 | 4 | 8 | 32 | 128
        } else {
            1 | 4 | 16 | 32 | 64
        };
        self.flags(pos) & mask == 0
    }

    /// Use the stored distance-weighted clocks for matrices. Detailed
    /// searches can divide a run between two timepoints by hop count.
    /// Divide before multiplying so the last hop retains the remainder.
    #[inline]
    pub(crate) fn clock(&self, pos: usize, departure: bool, equal_stops: bool) -> i32 {
        // Missing static clocks with explicit predictions become anchors.
        let gap = |at| self.flags(at) & (3 | 64 | 128) == 3;
        if equal_stops && gap(pos) {
            let mut left = pos;
            let mut right = pos;
            while left > 0 && gap(left) {
                left -= 1;
            }
            while right + 1 < self.arrivals.len() && gap(right) {
                right += 1;
            }
            if left < pos && pos < right {
                let start = i64::from(self.departures[left]);
                let step = (i64::from(self.arrivals[right]) - start) / ((right - left) as i64);
                return (start + step * ((pos - left) as i64)) as i32;
            }
        }
        if departure {
            self.departures[pos]
        } else {
            self.arrivals[pos]
        }
    }

    pub fn is_frequency(&self) -> bool {
        !self.frequencies.is_empty()
    }
}

/// Trips sharing route, stop sequence and pickup/drop-off types.
///
/// The stops and the trips are held by reference count: a clone of a
/// pattern holds the same ones, and a network derived from another (see
/// `crate::transit_scenario`) copies the trips of the patterns it
/// changes and nothing else.
#[derive(Debug, Clone, Default)]
pub struct Pattern {
    /// GTFS `route_id`, unscoped (R5 `RouteInfo.route_id`, what the results
    /// report in `routes`).
    pub route_id: String,
    pub route_type: i32,
    pub stops: Arc<[u32]>,
    /// Boarding / alighting allowed at each stop (only GTFS type 1 forbids).
    pub pickups: Arc<[bool]>,
    pub dropoffs: Arc<[bool]>,
    /// In R5 order: a stable sort by first departure.
    pub trips: Shared<Vec<TripSchedule>>,
    /// Service codes of the trips, sorted.
    pub services: Vec<u32>,
    pub has_frequencies: bool,
    pub has_schedules: bool,
}

/// When a service runs (R5 / gtfs-lib `Service.activeOn`).
#[derive(Debug, Clone, Default)]
pub struct Service {
    /// Monday-first weekdays, start and end `yyyymmdd` (as numbers, not
    /// checked to be dates).
    pub calendar: Option<([bool; 7], i32, i32)>,
    /// `yyyymmdd` -> whether the service runs (exception type 1); any
    /// other type removes the day.
    pub exceptions: HashMap<u32, bool>,
}

impl Service {
    /// `date` is `yyyymmdd`, `weekday` 0 = Monday.
    pub fn active_on(&self, date: u32, weekday: usize) -> bool {
        if let Some(&runs) = self.exceptions.get(&date) {
            return runs;
        }
        match self.calendar {
            Some((days, start, end)) => {
                let d = i64::from(date);
                i64::from(start) <= d && d <= i64::from(end) && days[weekday]
            }
            None => false,
        }
    }
}

/// Whether [`TransitLayer::from_feeds`] checks the feeds for the errors
/// of priority `HIGH`, for which the build is refused, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeedCheck {
    /// No check: load what can be read.
    None,
    /// Check each feed, then load it.
    Sequential,
    /// Check and load each feed at the same time, on two threads.
    Parallel,
}

/// The public transport of a network: the stops, trip patterns and
/// timetables of its GTFS feeds, with each stop
/// linked to the street network it was built with. Made by
/// [`build_from_dir`](crate::build_from_dir), together with that street
/// network; read-only once built.
#[derive(Debug, Clone, Default)]
pub struct TransitLayer {
    pub(crate) feed_ids: Vec<String>,
    pub(crate) zone: String,
    pub(crate) changes: Shared<super::rules::Rules>,
    pub(crate) paths: Shared<super::station::Paths>,
    /// `feed_id:stop_id`, in stop index order.
    pub(crate) stop_ids: Shared<Vec<String>>,
    pub(crate) stop_lat: Shared<Vec<f64>>,
    pub(crate) stop_lon: Shared<Vec<f64>>,
    /// Street vertex created for each stop, or -1 when unlinked.
    pub(crate) stop_vertex: Shared<Vec<i32>>,
    /// Unambiguous nearby metro OSM reference, zero otherwise.
    pub(crate) metro_ref: Shared<Vec<i64>>,
    pub(crate) services: Shared<Vec<Service>>,
    /// In one block of memory, as the searches read them; what each
    /// holds apart (its stops, its trips) is held by reference count
    /// (see [`Pattern`]).
    pub(crate) sequences: Shared<Vec<Box<[u32]>>>,
    pub(crate) patterns: Vec<Pattern>,
    pub(crate) patterns_for_stop: Shared<Vec<Vec<u32>>>,
    pub(crate) has_frequencies: bool,
    pub(crate) has_schedules: bool,
    /// Only present on an ephemeral query view. Preserve static template
    /// draw order when the same trip operates on a neighbouring day.
    pub(super) window_draws: Vec<super::window::DrawSource>,
    /// First pattern and offset in civil days for each appended calendar.
    pub(super) window_days: Vec<(usize, i64)>,
    /// Trips of all feeds left out of the timetable, by reason.
    pub(crate) dropped_trips: DroppedTrips,
    /// What was found in each feed, in loading order (see
    /// [`TransitLayer::feed_warnings`]).
    pub(crate) feed_reports: Vec<FeedReport>,
    /// Drawn, not routed on (`transit_network_to_sf()`; see
    /// `crate::inspect`): the `stop_name` of each stop (`None` when blank),
    /// R5's `RouteInfo` list, and per pattern its index in it and the
    /// shape of the trip that made the pattern (into `shapes`).
    pub(crate) stop_names: Shared<Vec<Option<String>>>,
    /// `service_id` of each service.
    pub(crate) service_ids: Shared<Vec<String>>,
    pub(crate) routes: Shared<Vec<RouteInfo>>,
    pub(crate) pattern_route: Vec<u32>,
    pub(crate) pattern_shape: Vec<Option<u32>>,
    /// Per pattern with a shape whose points and whose first trip's stop
    /// times all have `shape_dist_traveled`: R5's location of each stop
    /// along the shape found from those distances (`(segment, fraction as
    /// float)`, `TransitLayer.loadFromGtfs`). `None` when R5 projects the
    /// stops on the shape instead.
    pub(crate) pattern_shape_cuts: Shared<Vec<Option<ShapeCuts>>>,
    /// Shapes of `shapes.txt` as `[lon, lat]` points, in sequence order.
    pub(crate) shapes: Shared<Vec<Vec<[f64; 2]>>>,
    /// `shape_id` of each shape of `shapes`, as in its feed.
    pub(crate) shape_ids: Shared<Vec<String>>,
}

/// R5's `RouteInfo`: a GTFS route as it is reported, `None` for a blank
/// value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RouteInfo {
    pub agency_id: Option<String>,
    pub agency_name: Option<String>,
    pub route_id: String,
    pub short_name: Option<String>,
    pub long_name: Option<String>,
    pub route_type: i32,
}

/// Trips left out of the timetable while loading, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct DroppedTrips {
    /// No row in `stop_times.txt`.
    pub no_stop_times: usize,
    /// A `stop_times.txt` row names a stop missing from `stops.txt`.
    pub unknown_stop: usize,
    /// The `route_id` is missing from `routes.txt`.
    pub unknown_route: usize,
    /// The `service_id` is in neither `calendar.txt` nor `calendar_dates.txt`.
    pub unknown_service: usize,
    /// No time at the first or the last stop.
    pub missing_end_time: usize,
    /// A time earlier than the one before it (a negative hop or dwell).
    pub negative_time: usize,
    /// Frequency-based, with no valid `frequencies.txt` entry.
    pub invalid_frequencies: usize,
}

impl DroppedTrips {
    /// All trips left out.
    pub fn total(&self) -> usize {
        self.no_stop_times
            + self.unknown_stop
            + self.unknown_route
            + self.unknown_service
            + self.missing_end_time
            + self.negative_time
            + self.invalid_frequencies
    }

    fn add(&mut self, o: &DroppedTrips) {
        self.no_stop_times += o.no_stop_times;
        self.unknown_stop += o.unknown_stop;
        self.unknown_route += o.unknown_route;
        self.unknown_service += o.unknown_service;
        self.missing_end_time += o.missing_end_time;
        self.negative_time += o.negative_time;
        self.invalid_frequencies += o.invalid_frequencies;
    }
}

/// What loading one GTFS feed found. Some of it is a GTFS error of
/// priority `HIGH` (as gtfs-lib ranks it), for which the build is refused
/// unless such errors are ignored: see [`FeedReport::high_priority_cases`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FeedReport {
    /// The feed's `.zip` file.
    pub path: std::path::PathBuf,
    /// Entries of the tables read from a subfolder of the `.zip` rather than
    /// its root (gtfs-lib's `TableInSubdirectoryError`).
    pub tables_in_subfolder: Vec<String>,
    /// The feed has no `agency.txt` (gtfs-lib's `NoAgencyInFeedError`).
    pub no_agency: bool,
    /// Trips of this feed left out of the timetable, by reason. Only
    /// `unknown_stop` and `unknown_route` are errors of priority `HIGH`
    /// (`ReferentialIntegrityError`).
    pub dropped_trips: DroppedTrips,
}

impl FeedReport {
    /// The file name of the feed, as the warnings name it.
    pub fn file_name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    /// The errors of priority `HIGH` found in this feed, one phrase per
    /// case (empty when there are none): tables in a subfolder, no `agency.txt`, trips that refer
    /// to a stop or route that does not exist.
    pub fn high_priority_cases(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.tables_in_subfolder.is_empty() {
            let mut folders: Vec<&str> = Vec::new();
            for t in &self.tables_in_subfolder {
                let f = t.rsplit_once('/').map_or("", |(f, _)| f);
                if !folders.contains(&f) {
                    folders.push(f);
                }
            }
            let folders: Vec<String> = folders.iter().map(|f| format!("'{f}/'")).collect();
            out.push(format!(
                "its tables are in a subfolder of the .zip ({})",
                folders.join(", ")
            ));
        }
        if self.no_agency {
            out.push("it has no agency.txt".to_string());
        }
        let (stop, route) = (
            self.dropped_trips.unknown_stop,
            self.dropped_trips.unknown_route,
        );
        let trips = |n: usize| format!("{n} trip{} left out", if n == 1 { "" } else { "s" });
        let refer = |n: usize| if n == 1 { "it refers" } else { "they refer" };
        match (stop, route) {
            (0, 0) => {}
            (n, 0) => out.push(format!(
                "{} because {} to a stop that does not exist",
                trips(n),
                refer(n)
            )),
            (0, n) => out.push(format!(
                "{} because {} to a route that does not exist",
                trips(n),
                refer(n)
            )),
            (s, r) => out.push(format!(
                "{} ({s} refer{} to a stop that does not exist, {r} to a route that does not exist)",
                trips(s + r),
                if s == 1 { "s" } else { "" }
            )),
        }
        out
    }

    /// One warning for this feed naming every case of
    /// [`FeedReport::high_priority_cases`], or `None` when there are none.
    pub fn warning(&self) -> Option<String> {
        let found = self.high_priority_cases();
        (!found.is_empty()).then(|| feed_warning(&self.file_name(), &found.join("; ")))
    }

    /// One warning per case of [`FeedReport::high_priority_cases`].
    pub fn warnings_per_case(&self) -> Vec<String> {
        let file = self.file_name();
        self.high_priority_cases()
            .iter()
            .map(|c| feed_warning(&file, c))
            .collect()
    }
}

fn feed_warning(file: &str, found: &str) -> String {
    format!("GTFS feed '{file}': {found}. A network is built from this feed only because GTFS errors are ignored.")
}

/// WGS84 ellipsoidal distance in metres (Vincenty's inverse formula; R5 uses
/// GeoTools' `GeodeticCalculator`, which agrees far below a millimetre).
pub fn ellipsoidal_distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let a = 6_378_137.0f64;
    let f = 1.0 / 298.257_223_563;
    let b = a * (1.0 - f);
    let l = (lon2 - lon1).to_radians();
    let u1 = ((1.0 - f) * lat1.to_radians().tan()).atan();
    let u2 = ((1.0 - f) * lat2.to_radians().tan()).atan();
    let (sin_u1, cos_u1) = u1.sin_cos();
    let (sin_u2, cos_u2) = u2.sin_cos();
    let mut lambda = l;
    for _ in 0..200 {
        let (sin_l, cos_l) = lambda.sin_cos();
        let sin_sigma =
            ((cos_u2 * sin_l).powi(2) + (cos_u1 * sin_u2 - sin_u1 * cos_u2 * cos_l).powi(2)).sqrt();
        if sin_sigma == 0.0 {
            return 0.0;
        }
        let cos_sigma = sin_u1 * sin_u2 + cos_u1 * cos_u2 * cos_l;
        let sigma = sin_sigma.atan2(cos_sigma);
        let sin_alpha = cos_u1 * cos_u2 * sin_l / sin_sigma;
        let cos2_alpha = 1.0 - sin_alpha * sin_alpha;
        let cos_2sm = if cos2_alpha != 0.0 {
            cos_sigma - 2.0 * sin_u1 * sin_u2 / cos2_alpha
        } else {
            0.0
        };
        let c = f / 16.0 * cos2_alpha * (4.0 + f * (4.0 - 3.0 * cos2_alpha));
        let prev = lambda;
        lambda = l
            + (1.0 - c)
                * f
                * sin_alpha
                * (sigma
                    + c * sin_sigma * (cos_2sm + c * cos_sigma * (-1.0 + 2.0 * cos_2sm * cos_2sm)));
        if (lambda - prev).abs() < 1e-13 {
            let u_sq = cos2_alpha * (a * a - b * b) / (b * b);
            let big_a =
                1.0 + u_sq / 16384.0 * (4096.0 + u_sq * (-768.0 + u_sq * (320.0 - 175.0 * u_sq)));
            let big_b = u_sq / 1024.0 * (256.0 + u_sq * (-128.0 + u_sq * (74.0 - 47.0 * u_sq)));
            let delta_sigma = big_b
                * sin_sigma
                * (cos_2sm
                    + big_b / 4.0
                        * (cos_sigma * (-1.0 + 2.0 * cos_2sm * cos_2sm)
                            - big_b / 6.0
                                * cos_2sm
                                * (-3.0 + 4.0 * sin_sigma * sin_sigma)
                                * (-3.0 + 4.0 * cos_2sm * cos_2sm)));
            return b * big_a * (sigma - delta_sigma);
        }
    }
    // no convergence (nearly antipodal points): fall back to a sphere
    haversine_m(lat1, lon1, lat2, lon2)
}

/// The times of a trip's stops, or `None`.
type Interpolated = Option<(Vec<i32>, Vec<i32>)>;

/// Fill blank times as gtfs-lib `getInterpolatedStopTimesForTrip` does;
/// `None` when the first or last stop has no time. GeoTools'
/// `GeodeticCalculator` measures the hops around blank times and throws on
/// a latitude outside ±90° and on a longitude that is not finite (NaN
/// included; it measures any finite longitude): `Err` with the position of
/// such a stop.
fn interpolate(rows: &[&StopTime], coords: &[(f64, f64)]) -> Result<Interpolated, usize> {
    let n = rows.len();
    let mut arr: Vec<Option<i32>> = Vec::with_capacity(n);
    let mut dep: Vec<Option<i32>> = Vec::with_capacity(n);
    for r in rows {
        let (a, d) = match (r.arrival, r.departure) {
            (Some(a), None) => (Some(a), Some(a)),
            (None, Some(d)) => (Some(d), Some(d)),
            x => x,
        };
        arr.push(a);
        dep.push(d);
    }
    if arr[0].is_none() || arr[n - 1].is_none() {
        return Ok(None);
    }
    let valid = |(lat, lon): (f64, f64)| (-90.0..=90.0).contains(&lat) && lon.is_finite();
    let mut i = 1;
    while i < n {
        if arr[i].is_some() {
            i += 1;
            continue;
        }
        let a = i; // first untimed row
        let mut b = i;
        while arr[b].is_none() {
            b += 1;
        }
        // cumulative lengths from row a-1
        let mut cum = vec![0.0f64; b - a + 1];
        let mut total = 0.0;
        for k in a..=b {
            for j in [k - 1, k] {
                if !valid(coords[j]) {
                    return Err(j);
                }
            }
            let (lat0, lon0) = coords[k - 1];
            let (lat1, lon1) = coords[k];
            total += ellipsoidal_distance_m(lat0, lon0, lat1, lon1);
            cum[k - a] = total;
        }
        let start = dep[a - 1].expect("timed");
        // Java int arithmetic
        let span = f64::from(arr[b].expect("timed").wrapping_sub(start));
        for k in a..b {
            let t = java_int(f64::from(start) + span * (cum[k - a] / total));
            arr[k] = Some(t);
            dep[k] = Some(t);
        }
        i = b;
    }
    Ok(Some((
        arr.into_iter().map(|x| x.expect("filled")).collect(),
        dep.into_iter().map(|x| x.expect("filled")).collect(),
    )))
}

/// gtfs-lib's pattern key: route, stops, pickup types, drop-off types.
type PatternKey = (String, Vec<u32>, Vec<i32>, Vec<i32>);

/// The frequency entries of one trip in the order of gtfs-lib's set of
/// `(trip_id, Frequency)` tuples, which compares entries by
/// `start_time - o.start_time` in Java `int` arithmetic and keeps the first
/// of entries that compare equal. That comparison is a consistent order
/// when the start times differ by less than 2^31, and also with
/// `INT_MISSING` (an unreadable time) among start times that are all
/// positive (it sorts last) or all negative (first); otherwise which order
/// the set ends up in depends on its B-tree and `None` is returned.
fn java_frequency_order(entries: &[FrequencyEntry]) -> Option<Vec<FrequencyEntry>> {
    let missing = crate::gtfs::jparse::INT_MISSING;
    let read: Vec<i64> = entries
        .iter()
        .filter(|e| e.start != missing)
        .map(|e| i64::from(e.start))
        .collect();
    let (lo, hi) = (read.iter().min().copied(), read.iter().max().copied());
    let spread_ok = match (lo, hi) {
        (Some(lo), Some(hi)) => hi - lo < 1 << 31,
        _ => true,
    };
    let has_missing = read.len() < entries.len();
    // INT_MISSING compares above every positive start and below every
    // negative one; against 0 both ways
    let all_negative = hi.is_some_and(|hi| hi < 0);
    if !spread_ok || (has_missing && !all_negative && lo.is_some_and(|lo| lo <= 0)) {
        return None;
    }
    let key = |e: &FrequencyEntry| match (e.start == missing, all_negative) {
        (true, true) => i64::MIN,
        (true, false) => i64::MAX,
        _ => i64::from(e.start),
    };
    let mut out: Vec<FrequencyEntry> = Vec::with_capacity(entries.len());
    for e in entries {
        match out.binary_search_by_key(&key(e), key) {
            Ok(_) => {} // equal: the set keeps the first
            Err(i) => out.insert(i, *e),
        }
    }
    Some(out)
}

/// An error for a feed that R5 fails building from: `why`. The exception
/// R5 throws is named at each call, for reference; the message does not
/// carry it.
fn r5_fails(why: String, _exception: &str) -> GtfsError {
    GtfsError::R5Fails(format!(
        "{why}, and a transit network cannot be built from the feed"
    ))
}

/// Feed id: `feed_info.feed_id`, else the file name without `.zip`.
fn feed_id(feed: &Feed, path: &std::path::Path) -> String {
    feed.feed_id.clone().unwrap_or_else(|| {
        let name = path
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        name.strip_suffix(".zip")
            .map_or(name.clone(), str::to_string)
    })
}

/// R5's `new RouteInfo(route, gtfs.agency.get(route.agency_id))`, with the
/// route's agency as gtfs-lib's `Route.Loader` sets it: the `agency_id`
/// given, when `agency.txt` has it, else the only agency of the feed.
fn route_info(route: &crate::gtfs::feed::Route, agencies: &BTreeMap<&str, &str>) -> RouteInfo {
    let given =
        Some(route.agency_id.as_str()).filter(|id| !id.is_empty() && agencies.contains_key(id));
    let agency_id = given
        .or_else(|| (agencies.len() == 1).then(|| *agencies.keys().next().expect("one agency")));
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    RouteInfo {
        agency_id: agency_id.map(str::to_string),
        agency_name: agency_id.and_then(|id| some(agencies[id])),
        route_id: route.route_id.clone(),
        short_name: some(&route.short_name),
        long_name: some(&route.long_name),
        route_type: route.route_type,
    }
}

impl TransitLayer {
    pub(crate) fn sequence_at(&self, trip: &TripSchedule, pos: usize) -> u32 {
        if trip.sequence == 0 {
            pos as u32 + 1
        } else {
            self.sequences[trip.sequence as usize - 1][pos]
        }
    }

    /// All agencies in this network must declare the same service clock.
    /// The caller resolves civil timestamps to local GTFS seconds.
    pub fn agency_timezone(&self) -> &str {
        &self.zone
    }
    /// Stop, route and trip transfer rows used by detailed searches.
    pub fn n_transfer_rules(&self) -> usize {
        self.changes.len()
    }
    /// Number of scheduled (stay aboard, must reboard) pairs before day filtering.
    pub fn trip_links(&self) -> (usize, usize) {
        self.changes.links.counts()
    }

    /// Declared pairs referencing frequency templates without a vehicle identity.
    pub fn unsupported_trip_links(&self) -> u64 {
        self.changes.links.unsupported
    }

    /// The id of each feed, in loading order: the `feed_id` of its
    /// `feed_info.txt`, or else the file name without `.zip`. Empty when the network has no public transport.
    pub fn feed_ids(&self) -> &[String] {
        &self.feed_ids
    }

    /// Number of stops, all feeds together.
    pub fn n_stops(&self) -> usize {
        self.stop_ids.len()
    }

    /// Number of stops linked to the street network (a stop too far from
    /// any walkable street is not).
    pub fn n_linked_stops(&self) -> usize {
        self.stop_vertex.iter().filter(|&&v| v >= 0).count()
    }

    /// Number of trip patterns (trips of a route with the same stops), all
    /// feeds together.
    pub fn n_patterns(&self) -> usize {
        self.patterns.len()
    }

    /// Number of services (calendars), all feeds together.
    pub fn n_services(&self) -> usize {
        self.services.len()
    }

    /// Number of services running on `date` (`yyyymmdd`);
    /// [`RouteError::Invalid`](crate::RouteError::Invalid) when `date` is
    /// not a calendar date (see [`validate_date`](crate::validate_date)).
    pub fn n_services_active_on(&self, date: u32) -> Result<usize, crate::RouteError> {
        crate::validate_date(date)?;
        let wd = weekday(date);
        Ok(self
            .services
            .iter()
            .filter(|s| s.active_on(date, wd))
            .count())
    }

    /// Whether any trip runs by frequency (`frequencies.txt`) rather than
    /// by timetable; their departures are drawn at random (see
    /// [`TransitParams::seed`](crate::TransitParams::seed)).
    pub fn has_frequencies(&self) -> bool {
        self.has_frequencies
    }

    /// The first frequency trip (and its headway) with an entry whose
    /// headway is not positive, which R5 keeps and fails routing on.
    pub(crate) fn non_positive_headway(&self) -> Option<(&str, i32)> {
        self.patterns.iter().flat_map(|p| &p.trips).find_map(|t| {
            t.frequencies
                .iter()
                .find(|e| e.headway <= 0)
                .map(|e| (t.trip_id.as_str(), e.headway))
        })
    }

    /// Trips of all feeds left out of the timetable, by reason.
    pub fn dropped_trips(&self) -> DroppedTrips {
        self.dropped_trips
    }

    /// What was found in each feed, in loading order.
    pub fn feed_reports(&self) -> &[FeedReport] {
        &self.feed_reports
    }

    /// Load feeds given as the path (or file name) and the bytes of each
    /// `.zip`, in the order given; reading stops at the first error. The
    /// path names the feed in errors and reports and, without a
    /// `feed_info.feed_id`, gives the feed id.
    ///
    /// With `check`, each feed is first validated as gtfs-lib loads it
    /// (`crate::gtfs::validate`): a feed gtfs-lib fails on is an error at
    /// once; feeds with errors of priority `HIGH` are not loaded, the
    /// following feeds are still validated, and the error names them all
    /// ([`GtfsError::HighPriority`]): no network is built when any feed has
    /// one.
    pub(crate) fn from_feeds<'a>(
        feeds: impl IntoIterator<Item = Result<(std::path::PathBuf, Cow<'a, [u8]>), GtfsError>>,
        limits: Limits,
        check: FeedCheck,
        stations: &crate::street::stations::Stations,
        profile: crate::AccessProfile,
    ) -> Result<TransitLayer, GtfsError> {
        use crate::gtfs::validate::{validate, GtfsErrorPriority, Outcome};
        let high = |path: &std::path::Path, o: Outcome| match o {
            Outcome::Errors(e) => Ok(e
                .iter()
                .filter(|e| e.priority() == GtfsErrorPriority::High)
                .count()),
            Outcome::Fails(why) => Err(GtfsError::in_feed(path, GtfsError::GtfsLibFails(why))),
        };
        let mut layer = TransitLayer::default();
        layer.paths.profile = profile;
        let mut refused: Vec<(std::path::PathBuf, usize)> = Vec::new();
        for f in feeds {
            let (path, bytes) = f?;
            let loaded = match check {
                FeedCheck::None => Feed::read_zip_checked(&path, bytes, limits),
                _ if !refused.is_empty() => {
                    // already refused: only the errors of the rest count
                    let n = high(&path, validate(&bytes))?;
                    if n > 0 {
                        refused.push((path, n));
                    }
                    continue;
                }
                FeedCheck::Sequential => {
                    let n = high(&path, validate(&bytes))?;
                    if n > 0 {
                        refused.push((path, n));
                        continue;
                    }
                    Feed::read_zip_checked(&path, bytes, limits)
                }
                FeedCheck::Parallel => {
                    // the check and the load read the same bytes on two
                    // threads; the check decides, the load is kept only if
                    // the feed passes
                    enum Job<L> {
                        Check(Outcome),
                        Load(Box<L>),
                    }
                    let (bytes, path_ref) = (&*bytes, path.as_path());
                    let mut both = crate::sys::scoped([false, true], |load| {
                        if load {
                            Job::Load(Box::new(Feed::read_zip_checked(
                                path_ref,
                                Cow::Borrowed(bytes),
                                limits,
                            )))
                        } else {
                            Job::Check(validate(bytes))
                        }
                    });
                    let (Some(Job::Load(loaded)), Some(Job::Check(outcome))) =
                        (both.pop(), both.pop())
                    else {
                        unreachable!("one load and one check")
                    };
                    let loaded = *loaded;
                    let n = high(&path, outcome)?;
                    if n > 0 {
                        refused.push((path, n));
                        continue;
                    }
                    loaded
                }
            };
            let (feed, archive) = loaded.map_err(|e| {
                if check == FeedCheck::None {
                    e
                } else {
                    // gtfs-lib loads it with errors of lower priority only
                    GtfsError::NotRead(Box::new(e))
                }
            })?;
            let id = feed_id(&feed, &path);
            let dropped_trips = layer
                .add_feed(&feed, &id, stations)
                .map_err(|e| GtfsError::in_feed(&path, e))?;
            layer.dropped_trips.add(&dropped_trips);
            layer.feed_ids.push(id);
            layer.feed_reports.push(FeedReport {
                path,
                tables_in_subfolder: archive.tables_in_subfolder,
                no_agency: archive.no_agency,
                dropped_trips,
            });
        }
        if !refused.is_empty() {
            return Err(GtfsError::HighPriority(refused));
        }
        layer.changes.finish().map_err(GtfsError::R5Fails)?;
        layer.patterns_for_stop = vec![Vec::new(); layer.stop_ids.len()].into();
        for (pi, p) in layer.patterns.iter().enumerate() {
            for &s in p.stops.iter() {
                let list = &mut layer.patterns_for_stop[s as usize];
                if !list.contains(&(pi as u32)) {
                    list.push(pi as u32);
                }
            }
        }
        Ok(layer)
    }

    /// Warnings for the feeds built in spite of GTFS errors of priority
    /// `HIGH`, one per feed, in loading order (empty when there are
    /// none). Such feeds are built only with
    /// [`BuildOptions::ignore_gtfs_errors`](crate::BuildOptions::ignore_gtfs_errors);
    /// otherwise the build fails. The core never prints them; the CLI does.
    pub fn feed_warnings(&self) -> Vec<String> {
        self.feed_reports
            .iter()
            .filter_map(FeedReport::warning)
            .collect()
    }

    /// Add one feed, as R5's `TransitLayer.loadFromGtfs` does; returns the
    /// trips it left out. Fails where R5 throws while doing so.
    fn add_feed(
        &mut self,
        feed: &Feed,
        feed_id: &str,
        stations: &crate::street::stations::Stations,
    ) -> Result<DroppedTrips, GtfsError> {
        let invalid = |msg: &str| GtfsError::R5Fails(msg.into());
        if feed.clocks.is_empty() || feed.clocks.iter().any(|z| !super::rules::valid_zone(z)) {
            return Err(invalid("every agency requires a nonempty agency_timezone"));
        }
        if self.zone.is_empty() {
            self.zone = feed.clocks[0].clone();
        }
        if feed.clocks.iter().any(|z| z != &self.zone) {
            return Err(invalid(
                "different agency_timezone values require separate service clocks",
            ));
        }
        // Stops: every row, in stop_id order (gtfs-lib keeps tables in maps).
        let stops: BTreeMap<&str, &crate::gtfs::feed::Stop> =
            feed.stops.iter().map(|s| (s.stop_id.as_str(), s)).collect();
        let stop_offset = self.stop_ids.len();
        let mut stop_index: HashMap<&str, u32> = HashMap::new();
        for (i, (id, s)) in stops.iter().enumerate() {
            stop_index.insert(id, (stop_offset + i) as u32);
            self.stop_ids.push(format!("{feed_id}:{id}"));
            // The parent is only a spatial index anchor for indoor
            // nodes. A path through an unplaced node cannot supply a shape.
            let location = if matches!(s.location_type, 3 | 4) && s.lat.is_nan() && s.lon.is_nan() {
                *stops
                    .get(s.parent_station.as_str())
                    .ok_or_else(|| invalid("missing parent of indoor location"))?
            } else {
                *s
            };
            self.stop_lat.push(location.lat);
            self.stop_lon.push(location.lon);
            self.stop_vertex.push(-1);
            self.metro_ref
                .push(stations.matching(id, &s.stop_code, s.lat, s.lon));
            self.stop_names
                .push((!s.stop_name.is_empty()).then(|| s.stop_name.clone()));
        }

        self.paths
            .add(feed, &stops, &stop_index)
            .map_err(GtfsError::R5Fails)?;
        self.changes
            .add(feed, &stop_index)
            .map_err(GtfsError::R5Fails)?;
        // Services: calendar and calendar_dates ids, in service_id order.
        let mut services: BTreeMap<&str, Service> = BTreeMap::new();
        for c in &feed.calendars {
            let s = services.entry(c.service_id.as_str()).or_default();
            if s.calendar.is_none() {
                s.calendar = Some((c.days, c.start_date, c.end_date));
            }
        }
        for d in &feed.calendar_dates {
            let s = services.entry(d.service_id.as_str()).or_default();
            // gtfs-lib keeps a blank date under a null key, which no day
            // matches
            if let Some(date) = d.date {
                s.exceptions.entry(date).or_insert(d.exception_type == 1);
            }
        }
        let service_offset = self.services.len();
        let service_code: HashMap<&str, u32> = services
            .keys()
            .enumerate()
            .map(|(i, k)| (*k, (service_offset + i) as u32))
            .collect();
        self.service_ids
            .extend(services.keys().map(|k| k.to_string()));
        self.services.extend(services.into_values());

        let route_type: HashMap<&str, i32> = feed
            .routes
            .iter()
            .map(|r| (r.route_id.as_str(), r.route_type))
            .collect();
        // For RouteInfo: routes and agencies by id, a repeated id keeping
        // the last row (gtfs-lib's maps); an agency without an id is "NONE".
        let routes_by_id: HashMap<&str, &crate::gtfs::feed::Route> = feed
            .routes
            .iter()
            .map(|r| (r.route_id.as_str(), r))
            .collect();
        let agencies: BTreeMap<&str, &str> = feed
            .agencies
            .iter()
            .map(|(id, name)| {
                (
                    if id.is_empty() { "NONE" } else { id.as_str() },
                    name.as_str(),
                )
            })
            .collect();
        let mut route_index: HashMap<&str, u32> = HashMap::new();
        let mut shape_index: HashMap<&str, Option<u32>> = HashMap::new();

        // stop_times per trip, by stop_sequence; a repeated sequence keeps the last row.
        let mut times: HashMap<&str, BTreeMap<i32, &StopTime>> = HashMap::new();
        for st in &feed.stop_times {
            times
                .entry(st.trip_id.as_str())
                .or_default()
                .insert(st.stop_sequence, st);
        }
        // frequency entries per trip, in file order
        let mut freqs: HashMap<&str, Vec<FrequencyEntry>> = HashMap::new();
        for f in &feed.frequencies {
            freqs
                .entry(f.trip_id.as_str())
                .or_default()
                .push(FrequencyEntry {
                    start: f.start_time,
                    end: f.end_time,
                    headway: f.headway_secs,
                    exact: f.exact_times,
                });
        }

        let trips: BTreeMap<&str, &crate::gtfs::feed::Trip> =
            feed.trips.iter().map(|t| (t.trip_id.as_str(), t)).collect();
        self.changes
            .links
            .add(feed, &stops, &stop_index, &trips, &times, &freqs)
            .map_err(GtfsError::R5Fails)?;
        // gtfs-lib pattern key -> R5 pattern index
        let mut pattern_of: HashMap<PatternKey, usize> = HashMap::new();
        let first_pattern = self.patterns.len();
        let mut sequence_index = HashMap::<Vec<u32>, u32>::new();
        let mut dropped = DroppedTrips::default();
        for (trip_id, trip) in trips {
            // on-demand (GTFS-Flex) trips are not routed (R5 is never asked
            // for on-demand services)
            if feed.flex_trips.contains(trip_id) {
                continue;
            }
            // gtfs.routes.get(trip.route_id): MapDB refuses a null key
            let Some(route_id) = trip.route_id.as_deref() else {
                return Err(r5_fails(
                    format!("trip '{trip_id}' has no route_id"),
                    "NullPointerException",
                ));
            };
            let rows: Vec<&StopTime> = times
                .get(trip_id)
                .map_or_else(Vec::new, |r| r.values().copied().collect());
            if rows.is_empty() {
                dropped.no_stop_times += 1;
                continue;
            }
            let Some(stop_seq) = rows
                .iter()
                .map(|r| stop_index.get(r.stop_id.as_str()).copied())
                .collect::<Option<Vec<u32>>>()
            else {
                dropped.unknown_stop += 1; // referential integrity error
                continue;
            };
            let Some(&rtype) = route_type.get(route_id) else {
                dropped.unknown_route += 1;
                continue;
            };
            let wheelchair = u8::try_from(trip.wheelchair_accessible)
                .ok()
                .filter(|v| *v <= 2)
                .ok_or_else(|| invalid("invalid wheelchair_accessible"))?;
            // Keep vehicles in timetable and realtime diagnostics. Effective
            // boarding restrictions belong in the pattern key, otherwise two
            // trips with different declarations could share permissions.
            let profile = self.paths.profile;
            let mut key = (
                route_id.to_string(),
                stop_seq.clone(),
                rows.iter().map(|r| r.pickup_type).collect::<Vec<_>>(),
                rows.iter().map(|r| r.drop_off_type).collect::<Vec<_>>(),
            );
            if profile != crate::AccessProfile::Standard {
                for (i, &stop) in stop_seq.iter().enumerate() {
                    if !profile.permits(wheelchair) || !self.permits_call(stop) {
                        if key.2[i] >= 0 {
                            key.2[i] = 1;
                        }
                        if key.3[i] >= 0 {
                            key.3[i] = 1;
                        }
                    }
                }
            }
            let coords: Vec<(f64, f64)> = stop_seq
                .iter()
                .map(|&s| (self.stop_lat[s as usize], self.stop_lon[s as usize]))
                .collect();
            let interpolated = interpolate(&rows, &coords).map_err(|k| {
                r5_fails(
                    format!(
                        "stop '{}' of trip '{trip_id}', next to a stop time without a time, \
                         has no valid coordinates",
                        rows[k].stop_id
                    ),
                    "IllegalArgumentException",
                )
            })?;
            let Some((mut arrivals, mut departures)) = interpolated else {
                dropped.missing_end_time += 1;
                continue;
            };
            // reject the whole trip on any negative hop or dwell
            let mut prev_dep = i32::MIN;
            if (0..arrivals.len()).any(|i| {
                let bad = prev_dep > arrivals[i] || arrivals[i] > departures[i];
                prev_dep = departures[i];
                bad
            }) {
                dropped.negative_time += 1;
                continue;
            }
            // R5 makes the pattern only now, for a trip with valid times,
            // whatever happens to the trip next.
            let pi = match pattern_of.get(&key) {
                Some(&pi) => pi,
                None => {
                    // PickDropType.forGtfsCode: codes above 3 read as 0, a
                    // negative one is outside its array
                    if let Some(c) = key.2.iter().chain(&key.3).find(|&&c| c < 0) {
                        return Err(r5_fails(
                            format!(
                                "trip '{trip_id}' has the pickup or drop-off type {c}, which is \
                                 not a GTFS code"
                            ),
                            "ArrayIndexOutOfBoundsException",
                        ));
                    }
                    let ri = match route_index.get(route_id) {
                        Some(&ri) => ri,
                        None => {
                            let info = route_info(routes_by_id[route_id], &agencies);
                            // gtfs.agency.get(route.agency_id), the agency
                            // being null when the route names none and the
                            // feed has several
                            if info.agency_id.is_none() && agencies.len() > 1 {
                                return Err(r5_fails(
                                    format!(
                                        "route '{route_id}' names none of the {} agencies of \
                                         the feed",
                                        agencies.len()
                                    ),
                                    "NullPointerException",
                                ));
                            }
                            self.routes.push(info);
                            let ri = (self.routes.len() - 1) as u32;
                            route_index.insert(route_id, ri);
                            ri
                        }
                    };
                    let shape = match trip.shape_id.as_str() {
                        "" => None,
                        id => match shape_index.get(id) {
                            Some(&s) => s,
                            None => {
                                // gtfs-lib's getShape: no shape without
                                // points; JTS refuses a line of one point
                                let points = feed.shapes.get(id).filter(|p| !p.is_empty());
                                if points.is_some_and(|p| p.len() == 1) {
                                    return Err(r5_fails(
                                        format!(
                                            "shape '{id}' of trip '{trip_id}' has a single point"
                                        ),
                                        "IllegalArgumentException",
                                    ));
                                }
                                let s = points.map(|points| {
                                    self.shapes.push(
                                        points.values().map(|&(lon, lat)| [lon, lat]).collect(),
                                    );
                                    self.shape_ids.push(id.to_string());
                                    (self.shapes.len() - 1) as u32
                                });
                                shape_index.insert(id, s);
                                s
                            }
                        },
                    };
                    self.patterns.push(Pattern {
                        route_id: route_id.to_string(),
                        route_type: rtype,
                        stops: stop_seq.clone().into(),
                        pickups: key.2.iter().map(|&code| code != 1).collect(),
                        dropoffs: key.3.iter().map(|&code| code != 1).collect(),
                        ..Pattern::default()
                    });
                    self.pattern_route.push(ri);
                    let shape_dists = feed
                        .shape_dists
                        .get(trip.shape_id.as_str())
                        .filter(|m| m.values().all(|d| !d.is_nan()));
                    let cuts = match (shape, shape_dists) {
                        (Some(_), Some(m)) if rows.iter().all(|r| !r.shape_dist.is_nan()) => {
                            let dists: Vec<f64> = m.values().copied().collect();
                            Some(cuts_by_distance(&dists, rows.iter().map(|r| r.shape_dist)))
                        }
                        _ => None,
                    };
                    let by_dist = cuts.is_some();
                    // Without distances R5 projects each stop on the shape
                    // (JTS LocationIndexedLine, x scaled by the cosine of
                    // the first point's latitude); a stop that is no
                    // finite distance from any segment, as a stop without
                    // coordinates, leaves JTS without a location (NPE)
                    if let (Some(s), false) = (shape, by_dist) {
                        let points = &self.shapes[s as usize];
                        let nan = |p: &[f64; 2]| p[0].is_nan() || p[1].is_nan();
                        let no_segment = points[0][1].is_nan()
                            || points.windows(2).all(|w| nan(&w[0]) || nan(&w[1]));
                        if no_segment || coords.iter().any(|c| c.0.is_nan() || c.1.is_nan()) {
                            return Err(r5_fails(
                                format!(
                                    "trip '{trip_id}' has a stop or a shape without coordinates"
                                ),
                                "NullPointerException",
                            ));
                        }
                    }
                    self.pattern_shape.push(shape);
                    self.pattern_shape_cuts.push(cuts);
                    pattern_of.insert(key, self.patterns.len() - 1);
                    self.patterns.len() - 1
                }
            };
            // serviceCodeNumber.get(trip.service_id) is -1 for a blank
            // service_id, which fails when the trip is added below
            let service = match trip.service_id.as_deref() {
                None => None,
                Some(id) => match service_code.get(id) {
                    Some(&s) => Some(s),
                    None => {
                        dropped.unknown_service += 1;
                        continue;
                    }
                },
            };
            let mut frequencies = Vec::new();
            if let Some(f) = freqs.get(trip_id) {
                let Some(ordered) = java_frequency_order(f) else {
                    return Err(GtfsError::R5Fails(format!(
                        "the frequency entries of trip '{trip_id}' have start times that cannot \
                         be put in order (2^31 seconds or more apart, or unreadable ones \
                         mixed with others); correct their start_time in frequencies.txt"
                    )));
                };
                // TripSchedule.create: the trip is left out when every entry
                // ends before it starts; such entries are left out of the
                // others. A headway that is not positive is kept (it fails
                // routing, as in R5).
                frequencies = ordered.into_iter().filter(|e| e.start <= e.end).collect();
                if frequencies.is_empty() {
                    dropped.invalid_frequencies += 1;
                    continue;
                }
                TripSchedule::frequency_offsets(&mut arrivals, &mut departures).map_err(invalid)?;
            }
            let Some(service) = service else {
                return Err(r5_fails(
                    format!("trip '{trip_id}' has no service_id"),
                    "IndexOutOfBoundsException",
                ));
            };
            let p = &mut self.patterns[pi];
            if frequencies.is_empty() {
                p.has_schedules = true;
                self.has_schedules = true;
            } else {
                p.has_frequencies = true;
                self.has_frequencies = true;
            }
            if let Err(i) = p.services.binary_search(&service) {
                p.services.insert(i, service);
            }
            p.trips.push(TripSchedule {
                wheelchair,
                trip_id: trip_id.to_string(),
                sequence: if rows
                    .iter()
                    .enumerate()
                    .all(|(i, r)| r.stop_sequence as usize == i + 1)
                {
                    0
                } else {
                    let numbers = rows
                        .iter()
                        .map(|r| u32::try_from(r.stop_sequence))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| invalid("negative GTFS stop_sequence"))?;
                    if let Some(&known) = sequence_index.get(&numbers) {
                        known
                    } else {
                        self.sequences.push(numbers.clone().into_boxed_slice());
                        let id = u32::try_from(self.sequences.len())
                            .map_err(|_| invalid("too many stop sequences"))?;
                        sequence_index.insert(numbers, id);
                        id
                    }
                },
                direction_id: trip.direction_id,
                block_id: trip.block_id.clone(),
                headsign: trip.headsign.clone(),
                evidence: {
                    let facts = |row: &&StopTime| {
                        u8::from(row.arrival.is_none())
                            | (u8::from(row.departure.is_none()) << 1)
                            | (u8::from(row.approximate) << 2)
                            | (u8::from(row.pickup_type > 1) << 3)
                            | (u8::from(row.drop_off_type > 1) << 4)
                    };
                    if rows.iter().any(|r| facts(r) != 0) {
                        rows.iter().map(facts).collect()
                    } else {
                        Box::default()
                    }
                },
                service,
                arrivals,
                departures,
                frequencies,
            });
        }
        for p in &mut self.patterns[first_pattern..] {
            // TripSchedule.compareTo is departures[0] - other.departures[0]
            // in int arithmetic: an order only while they differ by less
            // than 2^31
            let first = p.trips.iter().map(|t| i64::from(t.departures[0]));
            if let (Some(lo), Some(hi)) = (first.clone().min(), first.max()) {
                if hi - lo >= 1 << 31 {
                    return Err(GtfsError::R5Fails(format!(
                        "the trips of route '{}' leave at times so far apart (2^31 \
                         seconds or more) that they cannot be sorted; correct their \
                         stop times",
                        p.route_id
                    )));
                }
            }
            p.trips.sort_by_key(|t| t.departures[0]); // stable
        }
        Ok(dropped)
    }

    /// Link external stops and entrances to the street network: a stop
    /// vertex, a split of the nearest walkable street, and a LINK pair whose
    /// length is the haversine distance from the stop to the street vertex.
    ///
    /// It changes `net`, so it drops any contraction hierarchy and grid
    /// linkage kept with it (see the invariant on `StreetNetwork`'s fields); the only caller,
    /// `build_from_dir`, links before the network is handed out.
    pub(crate) fn link_stops(&mut self, net: &mut StreetNetwork) {
        net.forget_kept();
        // Keep internal junctions even if the nearest street is too
        // far away. Exclude parent containers and isolated nodes that
        // have neither a street link nor a usable station edge.
        let mut connected = vec![false; self.stop_ids.len()];
        for link in &self.paths.links {
            if self.paths.active(link, false) {
                connected[link.from as usize] = true;
                connected[link.to as usize] = true;
            }
        }
        for (s, &indoor_link) in connected.iter().enumerate() {
            let indoor = self.paths.access[s] & super::station::INDOOR != 0;
            if indoor && !indoor_link {
                continue;
            }
            let (lat, lon) = (self.stop_lat[s], self.stop_lon[s]);
            let stop_vertex = parkride::add_vertex_fixed(
                net,
                java_int(lat * FIXED_FACTOR),
                java_int(lon * FIXED_FACTOR),
            );
            self.stop_vertex[s] = stop_vertex as i32;
            if indoor {
                continue;
            }
            let Some(street) = parkride::get_or_create_vertex_near(net, lat, lon, Mode::Walk)
            else {
                if !indoor_link {
                    self.stop_vertex[s] = -1;
                }
                continue;
            };
            let v = street as usize;
            let length_m = haversine_m(
                lat,
                lon,
                f64::from(net.v_lat[v]) / FIXED_FACTOR,
                f64::from(net.v_lon[v]) / FIXED_FACTOR,
            );
            parkride::add_link_pair(net, stop_vertex, street, (length_m * 1000.0) as i32, -1);
        }
        for (index, link) in self.paths.links.iter().enumerate() {
            if !self.paths.active(link, false) {
                continue;
            }
            let from = self.stop_vertex[link.from as usize];
            let to = self.stop_vertex[link.to as usize];
            if from >= 0 && to >= 0 {
                parkride::station_pair(
                    net,
                    from as u32,
                    to as u32,
                    link.length_mm,
                    link.seconds,
                    link.both,
                    (index as u32, self.paths.area_parent(link.from)),
                );
            }
        }
        crate::street::build::build_adjacency(net);
    }

    /// Link the stops from `first` on, added to a layer whose other stops
    /// are linked to `net` already, as [`TransitLayer::link_stops`] links
    /// every stop: in their order, each to the streets as the stops before
    /// it left them. `net` must be this layer's own copy of the streets
    /// (the hierarchies and grid linkages kept with it are dropped).
    ///
    /// Returns the street vertices next to what changed (the ends of each
    /// street the stops were linked to, whether it was cut or not): a
    /// walk that the new links or the cuts change passes one of them. An
    /// error with the index of the first stop that cannot be linked (none
    /// is then linked that a caller should keep).
    pub(crate) fn link_new_stops(
        &mut self,
        net: &mut StreetNetwork,
        first: usize,
    ) -> Result<Vec<u32>, usize> {
        net.forget_kept();
        let mut touched = Vec::new();
        let mut scratch = Vec::new();
        for s in first..self.stop_ids.len() {
            let (lat, lon) = (self.stop_lat[s], self.stop_lon[s]);
            // where the stop will be linked, before the streets change
            let Some(split) =
                crate::street::link::find_split(net, lat, lon, Mode::Walk, &mut scratch)
            else {
                return Err(s);
            };
            touched.extend([split.vertex0, split.vertex1]);
            let stop_vertex = parkride::add_vertex_fixed(
                net,
                java_int(lat * FIXED_FACTOR),
                java_int(lon * FIXED_FACTOR),
            );
            let Some(street) = parkride::get_or_create_vertex_near(net, lat, lon, Mode::Walk)
            else {
                return Err(s);
            };
            self.stop_vertex[s] = stop_vertex as i32;
            let v = street as usize;
            let length_m = haversine_m(
                lat,
                lon,
                f64::from(net.v_lat[v]) / FIXED_FACTOR,
                f64::from(net.v_lon[v]) / FIXED_FACTOR,
            );
            parkride::add_link_pair(net, stop_vertex, street, (length_m * 1000.0) as i32, -1);
        }
        crate::street::build::build_adjacency(net);
        touched.sort_unstable();
        touched.dedup();
        Ok(touched)
    }

    /// Active service codes for a date (`yyyymmdd`, weekday 0 = Monday).
    pub(crate) fn active_services(&self, date: u32, weekday: usize) -> Vec<bool> {
        self.services
            .iter()
            .map(|s| s.active_on(date, weekday))
            .collect()
    }
}

/// Whether a file name ends with `suffix`, case-sensitively (Java's
/// `String.endsWith`).
pub(crate) fn has_suffix(name: &std::ffi::OsStr, suffix: &str) -> bool {
    name.as_encoded_bytes().ends_with(suffix.as_bytes())
}

/// The `.zip` files of a directory (lower-case extension only)
/// in the order the operating system lists them, which is the order
/// [`build_from_dir`](crate::build_from_dir) loads feeds in.
pub fn gtfs_files_in_dir(
    dir: impl AsRef<std::path::Path>,
) -> std::io::Result<Vec<std::path::PathBuf>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if has_suffix(&e.file_name(), ".zip") {
            out.push(e.path());
        }
    }
    Ok(out)
}

/// Stop locations along a shape: `(segment, fraction as float)` per stop.
pub(crate) type ShapeCuts = Box<[(u32, f32)]>;

/// R5's stop locations along a shape from `shape_dist_traveled`
/// (`TransitLayer.loadFromGtfs`): for each stop's distance, the first
/// segment whose end is not before it (the last segment for a distance past
/// the end), the fraction `(dist - begin) / (end - begin)` taken as JTS's
/// `LinearLocation(segment, fraction)` normalizes it (clamped to [0, 1], a
/// fraction of 1 the next vertex, NaN kept), then stored as a `float`. The
/// distances are used as given: no unit, no check that they increase.
/// `shape` has at least two points.
pub(crate) fn cuts_by_distance(shape: &[f64], stops: impl Iterator<Item = f64>) -> ShapeCuts {
    stops
        .map(|dist| {
            let mut segment = 0usize;
            while segment + 2 < shape.len() && dist > shape[segment + 1] {
                segment += 1;
            }
            let (begin, end) = (shape[segment], shape[segment + 1]);
            // LinearLocation.normalize() (a NaN stays NaN)
            let mut frac = ((dist - begin) / (end - begin)).clamp(0.0, 1.0);
            if frac == 1.0 {
                frac = 0.0;
                segment += 1;
            }
            (segment as u32, frac as f32)
        })
        .collect()
}
