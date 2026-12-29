// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Public transport in a saved network: the layer (feeds, stops,
//! services, patterns with their trips, shapes) and the walking tables
//! (transfers and the streets reached on foot from each stop), written
//! and read here.
//!
//! Everything is saved as it is but the list of the patterns that call
//! at each stop, which is made again when reading, from the patterns and
//! exactly as the build makes it. Maps are written in the order of their
//! keys, so that the bytes do not depend on the order of a hash map.

use super::layer::{
    DroppedTrips, FeedReport, FrequencyEntry, Pattern, RouteInfo, Service, ShapeCuts, TransitLayer,
    TripSchedule,
};
use super::matrix::TransitData;
use crate::saved::io::{all_below, Read, Sink, Source};

/// A list of (stop or vertex, time or distance) pairs for each stop.
pub(crate) type Lists = (super::walk::TransferRows, Vec<bool>);

fn dropped_counts(d: &DroppedTrips) -> [usize; 7] {
    // every field by name: a new reason does not compile here
    let DroppedTrips {
        no_stop_times,
        unknown_stop,
        unknown_route,
        unknown_service,
        missing_end_time,
        negative_time,
        invalid_frequencies,
    } = *d;
    [
        no_stop_times,
        unknown_stop,
        unknown_route,
        unknown_service,
        missing_end_time,
        negative_time,
        invalid_frequencies,
    ]
}

fn save_dropped(d: &DroppedTrips, to: &mut Sink) {
    let all = dropped_counts(d);
    to.column(all.len(), all.iter().map(|&n| n as u64));
}

fn load_dropped(from: &mut Source) -> Read<DroppedTrips> {
    let v: Vec<u64> = from.vec_of(7, "trips left out")?;
    let n = |i: usize| usize::try_from(v[i]).map_err(|_| "trips left out: a count out of range");
    Ok(DroppedTrips {
        no_stop_times: n(0)?,
        unknown_stop: n(1)?,
        unknown_route: n(2)?,
        unknown_service: n(3)?,
        missing_end_time: n(4)?,
        negative_time: n(5)?,
        invalid_frequencies: n(6)?,
    })
}

/// The section of the feeds: their ids and what loading each found.
pub(crate) fn save_feeds(layer: &TransitLayer, to: &mut Sink) {
    let ids = &layer.feed_ids;
    to.strings(ids.len(), ids.iter().map(String::as_str));
    to.strings(1, std::iter::once(layer.zone.as_str()));
    let reports = &layer.feed_reports;
    let paths: Vec<String> = reports
        .iter()
        .map(|r| {
            r.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    to.strings(paths.len(), paths.iter().map(String::as_str));
    to.bools(reports.len(), reports.iter().map(|r| r.no_agency));
    to.offsets(
        reports.len(),
        reports.iter().map(|r| r.tables_in_subfolder.len()),
    );
    let tables = reports.iter().flat_map(|r| &r.tables_in_subfolder);
    to.strings(tables.clone().count(), tables.map(String::as_str));
    for r in reports {
        save_dropped(&r.dropped_trips, to);
    }
    save_dropped(&layer.dropped_trips, to);
}

/// The section of the stops.
pub(crate) fn save_stops(layer: &TransitLayer, to: &mut Sink) {
    let n = layer.stop_ids.len();
    to.strings(n, layer.stop_ids.iter().map(String::as_str));
    to.vec(&layer.stop_lat);
    to.vec(&layer.stop_lon);
    to.vec(&layer.stop_vertex);
    to.vec(&layer.metro_ref);
    to.opt_strings(
        layer.stop_names.len(),
        layer.stop_names.iter().map(Option::as_deref),
    );
    layer.changes.save(to);
    layer.paths.save(to, n);
}

/// The section of the services: their ids, calendars and exceptions (by
/// date).
pub(crate) fn save_services(layer: &TransitLayer, to: &mut Sink) {
    let ids = &layer.service_ids;
    to.strings(ids.len(), ids.iter().map(String::as_str));
    let s = &layer.services;
    let n = s.len();
    to.bools(n, s.iter().map(|s| s.calendar.is_some()));
    let cal = |s: &Service| s.calendar.unwrap_or_default();
    to.column(
        n,
        s.iter().map(|s| {
            let days = cal(s).0;
            (0..7).fold(0u8, |m, d| m | (u8::from(days[d]) << d))
        }),
    );
    to.column(n, s.iter().map(|s| cal(s).1));
    to.column(n, s.iter().map(|s| cal(s).2));
    to.offsets(n, s.iter().map(|s| s.exceptions.len()));
    let mut dates: Vec<(u32, bool)> = Vec::new();
    for s in s {
        let at = dates.len();
        dates.extend(s.exceptions.iter().map(|(&d, &runs)| (d, runs)));
        dates[at..].sort_unstable();
    }
    to.column(dates.len(), dates.iter().map(|d| d.0));
    to.bools(dates.len(), dates.iter().map(|d| d.1));
}

/// The section of the routes and patterns, with the trips of each
/// pattern and their times.
pub(crate) fn save_patterns(layer: &TransitLayer, to: &mut Sink) {
    let r = &layer.routes;
    let n = r.len();
    to.opt_strings(n, r.iter().map(|r| r.agency_id.as_deref()));
    to.opt_strings(n, r.iter().map(|r| r.agency_name.as_deref()));
    to.strings(n, r.iter().map(|r| r.route_id.as_str()));
    to.opt_strings(n, r.iter().map(|r| r.short_name.as_deref()));
    to.opt_strings(n, r.iter().map(|r| r.long_name.as_deref()));
    to.column(n, r.iter().map(|r| r.route_type));

    let p = &layer.patterns;
    let n = p.len();
    to.strings(n, p.iter().map(|p| p.route_id.as_str()));
    to.column(n, p.iter().map(|p| p.route_type));
    to.vec(&layer.pattern_route);
    to.offsets(n, p.iter().map(|p| p.stops.len()));
    let calls = p.iter().map(|p| p.stops.len()).sum();
    to.column(calls, p.iter().flat_map(|p| p.stops.iter().copied()));
    // one flag per stop, whatever the vectors hold (they go together)
    let pick = p.iter().flat_map(|p| p.pickups.iter().copied());
    to.bools(pick.clone().count(), pick);
    let drop = p.iter().flat_map(|p| p.dropoffs.iter().copied());
    to.bools(drop.clone().count(), drop);
    to.offsets(n, p.iter().map(|p| p.services.len()));
    let services = p.iter().flat_map(|p| p.services.iter().copied());
    to.column(services.clone().count(), services);
    to.bools(n, p.iter().map(|p| p.has_frequencies));
    to.bools(n, p.iter().map(|p| p.has_schedules));
    to.bool(layer.has_frequencies);
    to.bool(layer.has_schedules);

    to.offsets(n, p.iter().map(|p| p.trips.len()));
    let trips = || p.iter().flat_map(|p| &p.trips);
    let n = trips().count();
    to.strings(n, trips().map(|t| t.trip_id.as_ref()));
    to.column(n, trips().map(|t| t.service));
    to.column(n, trips().map(|t| t.wheelchair));
    // -1 for a trip without a direction
    to.column(n, trips().map(|t| t.direction_id.map_or(-1i32, i32::from)));
    to.opt_strings(n, trips().map(|t| layer.block_id(t)));
    to.opt_strings(n, trips().map(|t| layer.headsign(t)));
    let runs = &layer.sequences;
    to.offsets(runs.len(), runs.iter().map(|r| r.len()));
    let ids = runs.iter().flat_map(|r| r.iter().copied());
    to.column(ids.clone().count(), ids);
    to.column(n, trips().map(|t| t.sequence));
    to.offsets(n, trips().map(|t| t.evidence.len()));
    let evidence = trips().flat_map(|t| t.evidence.iter().copied());
    to.column(evidence.clone().count(), evidence);
    let arr = trips().flat_map(|t| t.arrivals().iter().copied());
    to.column(arr.clone().count(), arr);
    let dep = trips().flat_map(|t| t.departures().iter().copied());
    to.column(dep.clone().count(), dep);
    to.offsets(n, trips().map(|t| t.frequencies.len()));
    let freqs = || trips().flat_map(|t| &t.frequencies);
    let n = freqs().count();
    to.column(n, freqs().map(|f| f.start));
    to.column(n, freqs().map(|f| f.end));
    to.column(n, freqs().map(|f| f.headway));
    to.bools(n, freqs().map(|f| f.exact));
}

/// The section of the shapes: the points of each, the shape of each
/// pattern and where its stops lie along it.
pub(crate) fn save_shapes(layer: &TransitLayer, to: &mut Sink) {
    let s = &layer.shapes;
    to.offsets(s.len(), s.iter().map(Vec::len));
    let points = || s.iter().flatten();
    let n = points().count();
    to.column(n, points().map(|p| p[0]));
    to.column(n, points().map(|p| p[1]));
    to.strings(s.len(), layer.shape_ids.iter().map(String::as_str));
    let of = &layer.pattern_shape;
    to.column(of.len(), of.iter().map(|s| s.map_or(-1, i64::from)));
    let cuts = &layer.pattern_shape_cuts;
    to.bools(cuts.len(), cuts.iter().map(Option::is_some));
    let len = |c: &Option<ShapeCuts>| c.as_ref().map_or(0, |c| c.len());
    to.offsets(cuts.len(), cuts.iter().map(len));
    let all = || cuts.iter().flatten().flat_map(|c| c.iter());
    let n = all().count();
    to.column(n, all().map(|c| c.0));
    to.column(n, all().map(|c| c.1));
}

fn save_lists(lists: &[&[(u32, i32)]], to: &mut Sink) {
    to.offsets(lists.len(), lists.iter().map(|l| l.len()));
    let n = lists.iter().map(|l| l.len()).sum();
    to.column(n, lists.iter().flat_map(|l| l.iter().map(|x| x.0)));
    to.column(n, lists.iter().flat_map(|l| l.iter().map(|x| x.1)));
}

/// The section of the transfers between stops (after whether the network
/// has walking tables at all).
pub(crate) fn save_transfers(data: Option<&TransitData>, to: &mut Sink) {
    to.bool(data.is_some());
    let lists: Vec<&[(u32, i32)]> = data.map_or(Vec::new(), |d| {
        d.transfers.base.iter().map(Vec::as_slice).collect()
    });
    save_lists(&lists, to);
    if let Some(data) = data {
        to.bools(lists.len(), data.timed_origins.iter().copied());
    }
}

/// The feeds section as read.
pub(crate) struct Feeds {
    feed_ids: Vec<String>,
    zone: String,
    feed_reports: Vec<FeedReport>,
    dropped_trips: DroppedTrips,
}

/// Read the section of the feeds.
pub(crate) fn load_feeds(from: &mut Source) -> Read<Feeds> {
    let feed_ids = from.strings_any("feed ids")?;
    let zone = from.strings(1, "agency time zone")?.remove(0);
    if (!feed_ids.is_empty() && !super::rules::valid_zone(&zone))
        || (feed_ids.is_empty() && !zone.is_empty())
    {
        return Err("invalid agency time zone".into());
    }
    let paths = from.strings_any("feed files")?;
    let n = paths.len();
    if n != feed_ids.len() {
        return Err("feed report count differs from feed ID count".into());
    }
    let no_agency = from.bools(n, "feeds")?;
    let off = from.offsets(n, "feed tables")?;
    let mut tables = from.strings(off.total(), "feed tables")?.into_iter();
    let mut feed_reports = Vec::with_capacity(n);
    for (i, path) in paths.into_iter().enumerate() {
        feed_reports.push(FeedReport {
            path: path.into(),
            tables_in_subfolder: tables.by_ref().take(off.range(i).len()).collect(),
            no_agency: no_agency[i],
            dropped_trips: load_dropped(from)?,
        });
    }
    let dropped_trips = load_dropped(from)?;
    from.end()?;
    // A public count must fit in usize at both feed and network scope.
    // Sum by reason before any caller can rely on DroppedTrips::total.
    let mut totals = [0usize; 7];
    for report in &feed_reports {
        for (total, count) in totals.iter_mut().zip(dropped_counts(&report.dropped_trips)) {
            *total = total
                .checked_add(count)
                .ok_or("feed exclusion count overflow")?;
        }
    }
    if totals != dropped_counts(&dropped_trips) {
        return Err("feed exclusion counts differ from network totals".into());
    }
    totals
        .into_iter()
        .try_fold(0usize, usize::checked_add)
        .ok_or("network exclusion count overflow")?;
    Ok(Feeds {
        feed_ids,
        zone,
        feed_reports,
        dropped_trips,
    })
}

/// The stops section as read.
pub(crate) struct Stops {
    stop_ids: Vec<String>,
    stop_lat: Vec<f64>,
    stop_lon: Vec<f64>,
    stop_vertex: Vec<i32>,
    metro_ref: Vec<i64>,
    stop_names: Vec<Option<String>>,
    changes: super::rules::Rules,
    paths: super::station::Paths,
}

impl Stops {
    pub(crate) fn n(&self) -> usize {
        self.stop_ids.len()
    }
}

impl Services {
    pub(crate) fn n(&self) -> usize {
        self.services.len()
    }
}

/// Read the section of the stops of a network of `n_vertices` street
/// vertices: an error for a stop linked to a vertex that does not exist.
pub(crate) fn load_stops(from: &mut Source, n_vertices: usize, legacy: bool) -> Read<Stops> {
    let stop_ids = from.strings_any("stop ids")?;
    let n = stop_ids.len();
    if n > i32::MAX as usize {
        return Err(format!("stops: {n} of them"));
    }
    let stop_lat = from.vec_of(n, "stop latitudes")?;
    let stop_lon = from.vec_of(n, "stop longitudes")?;
    let stop_vertex: Vec<i32> = from.vec_of(n, "stop vertices")?;
    if let Some(v) = stop_vertex
        .iter()
        .find(|&&v| v < -1 || v as i64 >= n_vertices as i64)
    {
        return Err(format!("stop vertices: vertex {v} of {n_vertices}"));
    }
    let metro_ref: Vec<i64> = from.vec_of(n, "metro references")?;
    if metro_ref.iter().any(|id| *id < 0) {
        return Err("invalid metro reference".into());
    }
    let stop_names = from.opt_strings(n, "stop names")?;
    let changes = super::rules::Rules::load(from, &stop_ids)?;
    let paths = super::station::Paths::load(from, &stop_ids, legacy)?;
    from.end()?;
    Ok(Stops {
        stop_ids,
        stop_lat,
        stop_lon,
        stop_vertex,
        metro_ref,
        stop_names,
        paths,
        changes,
    })
}

/// The services section as read.
pub(crate) struct Services {
    service_ids: Vec<String>,
    services: Vec<Service>,
}

/// Read the section of the services.
pub(crate) fn load_services(from: &mut Source) -> Read<Services> {
    let service_ids = from.strings_any("service ids")?;
    let n = service_ids.len();
    let has_calendar = from.bools(n, "calendars")?;
    let days: Vec<u8> = from.vec_of(n, "calendars")?;
    let start: Vec<i32> = from.vec_of(n, "calendars")?;
    let end: Vec<i32> = from.vec_of(n, "calendars")?;
    let off = from.offsets(n, "calendar dates")?;
    let dates: Vec<u32> = from.vec_of(off.total(), "calendar dates")?;
    let runs = from.bools(off.total(), "calendar dates")?;
    from.end()?;
    let mut services = Vec::with_capacity(n);
    for i in 0..n {
        if days[i] >= 1 << 7 {
            return Err("calendars: more than seven days".to_string());
        }
        let r = off.range(i);
        if dates[r.clone()].windows(2).any(|w| w[0] >= w[1]) {
            return Err("calendar dates: out of order".to_string());
        }
        services.push(Service {
            calendar: has_calendar[i].then(|| {
                let week = std::array::from_fn(|d| days[i] >> d & 1 == 1);
                (week, start[i], end[i])
            }),
            exceptions: r.map(|k| (dates[k], runs[k])).collect(),
        });
    }
    Ok(Services {
        service_ids,
        services,
    })
}

/// The routes and patterns section as read.
pub(crate) struct Patterns {
    labels: super::labels::Labels,
    sequences: Vec<Box<[u32]>>,
    routes: Vec<RouteInfo>,
    patterns: Vec<Pattern>,
    pattern_route: Vec<u32>,
    has_frequencies: bool,
    has_schedules: bool,
}

/// Read the section of the routes and patterns of a layer of `n_stops`
/// stops and `n_services` services. An error unless every pattern has a
/// stop, its stops and its trips' services exist, each trip has a time at
/// every stop, and the summaries kept with the patterns (their services,
/// whether they hold frequency or timetable trips) are those of their
/// trips.
pub(crate) fn load_patterns(
    from: &mut Source,
    n_stops: usize,
    n_services: usize,
) -> Read<Patterns> {
    let agency_ids = from.opt_strings_any("routes")?;
    let n = agency_ids.len();
    let agency_names = from.opt_strings(n, "routes")?;
    let route_ids = from.strings(n, "routes")?;
    let short_names = from.opt_strings(n, "routes")?;
    let long_names = from.opt_strings(n, "routes")?;
    let route_types: Vec<i32> = from.vec_of(n, "routes")?;
    let mut columns = (
        agency_ids.into_iter(),
        agency_names.into_iter(),
        route_ids.into_iter(),
        short_names.into_iter(),
        long_names.into_iter(),
    );
    let mut routes = Vec::with_capacity(n);
    for &route_type in &route_types {
        let mut next = || -> Option<RouteInfo> {
            Some(RouteInfo {
                agency_id: columns.0.next()?,
                agency_name: columns.1.next()?,
                route_id: columns.2.next()?,
                short_name: columns.3.next()?,
                long_name: columns.4.next()?,
                route_type,
            })
        };
        routes.push(next().ok_or("routes: a column too short")?);
    }

    let pattern_route_ids = from.strings_any("patterns")?;
    let n = pattern_route_ids.len();
    let pattern_types: Vec<i32> = from.vec_of(n, "patterns")?;
    let pattern_route: Vec<u32> = from.vec_of(n, "pattern routes")?;
    all_below(&pattern_route, routes.len(), "pattern routes")?;
    let stop_off = from.offsets(n, "pattern stops")?;
    let stops: Vec<u32> = from.vec_of(stop_off.total(), "pattern stops")?;
    all_below(&stops, n_stops, "pattern stops")?;
    let pickups = from.bools(stops.len(), "pattern stops")?;
    let dropoffs = from.bools(stops.len(), "pattern stops")?;
    let service_off = from.offsets(n, "pattern services")?;
    let services: Vec<u32> = from.vec_of(service_off.total(), "pattern services")?;
    let has_f = from.bools(n, "patterns")?;
    let has_s = from.bools(n, "patterns")?;
    let (has_frequencies, has_schedules) = (from.bool()?, from.bool()?);

    let trip_off = from.offsets(n, "trips")?;
    let n_trips = trip_off.total();
    let trip_ids = from.texts(n_trips, "trips")?;
    let trip_service: Vec<u32> = from.vec_of(n_trips, "trip services")?;
    all_below(&trip_service, n_services, "trip services")?;
    let chair: Vec<u8> = from.vec_of(n_trips, "trip wheelchair accessibility")?;
    if chair.iter().any(|&v| v > 2) {
        return Err("invalid wheelchair accessibility".into());
    }
    let trip_direction: Vec<i32> = from.vec_of(n_trips, "trip directions")?;
    if let Some(d) = trip_direction.iter().find(|d| !(-1..=1).contains(*d)) {
        return Err(format!("trip directions: {d} is not 0, 1 or none"));
    }
    let trip_blocks = from.optional_texts(n_trips, "trip blocks")?;
    let headsigns = from.optional_texts(n_trips, "trip headsigns")?;
    let mut labels = super::labels::Labels::default();
    let mut index = super::labels::Index::default();
    let offsets = from.offsets_any("stop sequences")?;
    let numbers = from.column::<u32>(offsets.total(), "stop sequences")?;
    let mut sequences = Vec::with_capacity(offsets.n());
    for i in 0..offsets.n() {
        let run: Box<[u32]> = numbers.slice(offsets.range(i)).collect();
        if run.is_empty() || run.windows(2).any(|p| p[0] >= p[1]) {
            return Err("GTFS stop sequences must increase".into());
        }
        sequences.push(run);
    }
    let references: Vec<u32> = from.vec_of(n_trips, "stop sequence references")?;
    let evidence_off = from.offsets(n_trips, "event evidence")?;
    let flags = from.column::<u8>(evidence_off.total(), "event evidence")?;
    // The section is already resident. Decode each pair of slices directly
    // into final storage. Identical columns share the same slice.
    let n_times = (0..n)
        .try_fold(0usize, |sum, p| {
            sum.checked_add(
                stop_off
                    .range(p)
                    .len()
                    .checked_mul(trip_off.range(p).len())?,
            )
        })
        .ok_or("stop time count overflow")?;
    let arrivals = from.column::<i32>(n_times, "arrivals")?;
    let departures = from.column::<i32>(n_times, "departures")?;
    let freq_off = from.offsets(n_trips, "frequencies")?;
    let n_freq = freq_off.total();
    let start: Vec<i32> = from.vec_of(n_freq, "frequencies")?;
    let end: Vec<i32> = from.vec_of(n_freq, "frequencies")?;
    let headway: Vec<i32> = from.vec_of(n_freq, "frequencies")?;
    let exact = from.bools(n_freq, "frequencies")?;
    from.end()?;

    let mut patterns = Vec::with_capacity(n);
    let mut times = 0usize; // stop times taken so far
    for (p, route_id) in pattern_route_ids.into_iter().enumerate() {
        let r = stop_off.range(p);
        let n_calls = r.len();
        if n_calls == 0 {
            return Err("patterns: one without stops".to_string());
        }
        let mut trips = Vec::with_capacity(trip_off.range(p).len());
        for t in trip_off.range(p) {
            let at = times
                ..times
                    .checked_add(n_calls)
                    .filter(|&e| e <= n_times)
                    .ok_or("stop times: fewer than the trips have stops")?;
            times = at.end;
            let mut trip = TripSchedule {
                trip_id: trip_ids.get(t).into(),
                service: trip_service[t],
                wheelchair: chair[t],
                sequence: {
                    let id = references[t] as usize;
                    if id != 0 && sequences.get(id - 1).is_none_or(|v| v.len() != n_calls) {
                        return Err("invalid trip stop sequence reference".into());
                    }
                    references[t]
                },
                direction_id: u8::try_from(trip_direction[t]).ok(),
                block_id: index.store(&mut labels, trip_blocks.get(t)),
                headsign: index.store(&mut labels, headsigns.get(t)),
                evidence: {
                    let r = evidence_off.range(t);
                    if !r.is_empty() && r.len() != n_calls {
                        return Err("event evidence length does not match trip".into());
                    }
                    let data: Box<[u8]> = flags.slice(r).collect();
                    if data.first().is_some_and(|v| v & 3 == 3)
                        || data.last().is_some_and(|v| v & 3 == 3)
                    {
                        return Err("invalid event evidence".into());
                    }
                    data
                },
                times: super::events::EventTimes::decode(&arrivals, &departures, at),
                frequencies: freq_off
                    .range(t)
                    .map(|k| FrequencyEntry {
                        start: start[k],
                        end: end[k],
                        headway: headway[k],
                        exact: exact[k],
                    })
                    .collect(),
            };
            // Earlier format-7 writers used the first arrival as zero.
            // Retain every service and pattern index during normalization.
            if trip.is_frequency() && trip.departures()[0] != 0 {
                if trip.arrivals()[0] != 0 || trip.departures()[0] < 0 {
                    return Err("invalid frequency template anchor".into());
                }
                let (arr, dep) = trip.times.separate();
                TripSchedule::frequency_offsets(arr, dep)?;
            }
            trips.push(trip);
        }
        let pattern = Pattern {
            route_id,
            route_type: pattern_types[p],
            stops: stops[r.clone()].to_vec().into(),
            pickups: pickups[r.clone()].to_vec().into(),
            dropoffs: dropoffs[r].to_vec().into(),
            trips: trips.into(),
            services: services[service_off.range(p)].to_vec(),
            has_frequencies: has_f[p],
            has_schedules: has_s[p],
        };
        // what the build derives from the trips
        let mut of_trips: Vec<u32> = pattern.trips.iter().map(|t| t.service).collect();
        of_trips.sort_unstable();
        of_trips.dedup();
        if pattern.services != of_trips
            || pattern.has_frequencies != pattern.trips.iter().any(TripSchedule::is_frequency)
            || pattern.has_schedules != pattern.trips.iter().any(|t| !t.is_frequency())
        {
            return Err("patterns: a summary that is not that of the trips".to_string());
        }
        patterns.push(pattern);
    }
    if times != n_times {
        return Err("stop times: more than the trips have stops".to_string());
    }
    if has_frequencies != patterns.iter().any(|p| p.has_frequencies)
        || has_schedules != patterns.iter().any(|p| p.has_schedules)
    {
        return Err("patterns: a summary that is not that of the trips".to_string());
    }
    drop(index);
    labels.finish();
    Ok(Patterns {
        labels,
        sequences,
        routes,
        patterns,
        pattern_route,
        has_frequencies,
        has_schedules,
    })
}

/// Read the section of the shapes and put the layer together. An error
/// unless each pattern's shape exists and, where the stops' places along
/// it are saved, there is one per stop, on the shape.
pub(crate) fn load_layer(
    feeds: Feeds,
    stops: Stops,
    services: Services,
    patterns: Patterns,
    from: &mut Source,
) -> Read<TransitLayer> {
    let off = from.offsets_any("shapes")?;
    let lon = from.column::<f64>(off.total(), "shape points")?;
    let lat = from.column::<f64>(off.total(), "shape points")?;
    let shapes: Vec<Vec<[f64; 2]>> = (0..off.n())
        .map(|i| {
            lon.slice(off.range(i))
                .zip(lat.slice(off.range(i)))
                .map(|(x, y)| [x, y])
                .collect()
        })
        .collect();
    let shape_ids = from.strings(off.n(), "shape ids")?;
    let n = patterns.patterns.len();
    let of: Vec<i64> = from.vec_of(n, "pattern shapes")?;
    let mut pattern_shape = Vec::with_capacity(n);
    for &s in &of {
        pattern_shape.push(match s {
            -1 => None,
            s if s >= 0 && (s as u64) < shapes.len() as u64 => Some(s as u32),
            s => return Err(format!("pattern shapes: shape {s} of {}", shapes.len())),
        });
    }
    let has_cuts = from.bools(n, "shape cuts")?;
    let cut_off = from.offsets(n, "shape cuts")?;
    let segment: Vec<u32> = from.vec_of(cut_off.total(), "shape cuts")?;
    let fraction: Vec<f32> = from.vec_of(cut_off.total(), "shape cuts")?;
    from.end()?;
    let mut pattern_shape_cuts = Vec::with_capacity(n);
    for p in 0..n {
        let r = cut_off.range(p);
        if !has_cuts[p] {
            if !r.is_empty() {
                return Err("shape cuts: cuts of a pattern without them".to_string());
            }
            pattern_shape_cuts.push(None);
            continue;
        }
        // one location per stop, each a point of the pattern's shape (a
        // fraction of 1 or more stands for the next point)
        let points = pattern_shape[p].map_or(0, |s| shapes[s as usize].len());
        let on_shape = |k: usize| {
            let next = usize::from(fraction[k] >= 1.0);
            (segment[k] as usize).saturating_add(next) < points
        };
        if r.len() != patterns.patterns[p].stops.len() || !r.clone().all(on_shape) {
            return Err("shape cuts: not one per stop, on the pattern's shape".to_string());
        }
        let cuts: ShapeCuts = r.map(|k| (segment[k], fraction[k])).collect();
        pattern_shape_cuts.push(Some(cuts));
    }

    // as `TransitLayer::from_feeds` lists them
    let mut patterns_for_stop = vec![Vec::new(); stops.stop_ids.len()];
    for (pi, p) in patterns.patterns.iter().enumerate() {
        for &s in p.stops.iter() {
            let list: &mut Vec<u32> = &mut patterns_for_stop[s as usize];
            if !list.contains(&(pi as u32)) {
                list.push(pi as u32);
            }
        }
    }
    if services.service_ids.len() != services.services.len() {
        return Err("services: ids and calendars apart".to_string());
    }
    // Every field by name: a field added to the layer and not saved does
    // not compile here.
    Ok(TransitLayer {
        departure_orders: Default::default(),
        zone: feeds.zone,
        changes: stops.changes.into(),
        paths: stops.paths.into(),
        feed_ids: feeds.feed_ids,
        stop_ids: stops.stop_ids.into(),
        stop_lat: stops.stop_lat.into(),
        stop_lon: stops.stop_lon.into(),
        stop_vertex: stops.stop_vertex.into(),
        services: services.services.into(),
        sequences: patterns.sequences.into(),
        labels: patterns.labels.into(),
        patterns: patterns.patterns,
        patterns_for_stop: patterns_for_stop.into(),
        // Transient calendar views are rebuilt from the stored base graph.
        window_draws: Vec::new(),
        window_days: Vec::new(),
        has_frequencies: patterns.has_frequencies,
        has_schedules: patterns.has_schedules,
        dropped_trips: feeds.dropped_trips,
        feed_reports: feeds.feed_reports,
        stop_names: stops.stop_names.into(),
        metro_ref: stops.metro_ref.into(),
        service_ids: services.service_ids.into(),
        routes: patterns.routes.into(),
        pattern_route: patterns.pattern_route,
        pattern_shape,
        pattern_shape_cuts: pattern_shape_cuts.into(),
        shapes: shapes.into(),
        shape_ids: shape_ids.into(),
    })
}

/// Lists of `(index, millimetres)` with every index below `bound`, read
/// straight from the section (these are the largest tables of a network).
fn load_lists(from: &mut Source, n: usize, bound: usize, what: &str) -> Read<Vec<Vec<(u32, i32)>>> {
    let off = from.offsets(n, what)?;
    let index = from.column::<u32>(off.total(), what)?;
    if let Some(x) = index.iter().find(|&x| x as usize >= bound) {
        return Err(format!("{what}: index {x} of {bound}"));
    }
    let mm = from.column::<i32>(off.total(), what)?;
    Ok((0..n)
        .map(|i| {
            index
                .slice(off.range(i))
                .zip(mm.slice(off.range(i)))
                .collect()
        })
        .collect())
}

/// Read the section of the transfers of a layer of `n_stops` stops:
/// `None` for a network without walking tables.
pub(crate) fn load_transfers(from: &mut Source, n_stops: usize) -> Read<Option<Lists>> {
    let has = from.bool()?;
    let n = if has { n_stops } else { 0 };
    let lists = load_lists(from, n, n_stops, "transfers")?;
    let timed = if has {
        from.bools(n, "timed transfer flags")?
    } else {
        Vec::new()
    };
    from.end()?;
    Ok(has.then_some((lists, timed)))
}

/// Validate the walking model and reconstitute only the stop lookup.
/// Vertex-to-stop distances are derived from the validated street graph.
pub(crate) fn load_data(
    transfers: Option<Lists>,
    layer: &TransitLayer,
    net: &crate::StreetNetwork,
    from: &mut Source,
) -> Read<Option<TransitData>> {
    if from.u64()? != super::walk::EGRESS_LIMIT_MM as u64 {
        return Err("unsupported egress radius".into());
    }
    from.end()?;
    if transfers.is_some() == layer.feed_ids.is_empty() {
        return Err("inconsistent feeds and transfers".into());
    }
    layer.check_station_edges(net)?;
    let cap = layer
        .paths
        .links
        .iter()
        .fold(super::walk::TRANSFER_LIMIT_MM, |value, p| {
            // Each length-based station step can round up by as much
            // as one second in the reference (1 m/s) transfer table.
            value.saturating_add(p.seconds.max(1) * 1000)
        });
    if transfers.as_ref().is_some_and(|(lists, timed)| {
        lists.iter().zip(timed).any(|(row, &fixed)| {
            let limit = if fixed {
                cap
            } else {
                super::walk::TRANSFER_LIMIT_MM
            };
            row.iter().any(|&(_, d)| !(0..=limit).contains(&d))
        })
    }) {
        return Err("transfer distance outside walking radius".into());
    }
    Ok(transfers.map(|rows| TransitData::with_transfers(net, layer, rows)))
}

pub(crate) fn save_scenario(t: &crate::TransitScenarioSummary, to: &mut Sink) {
    let n = t.len();
    to.strings(n, t.kind.iter().map(String::as_str));
    to.strings(n, t.route_id.iter().map(String::as_str));
    to.bools(n, t.factor.iter().map(Option::is_some));
    to.column(n, t.factor.iter().map(|f| f.unwrap_or(0.0)));
    to.column(n, t.patterns.iter().copied());
    to.column(n, t.stops_added.iter().copied());
    to.column(n, t.trips_before.iter().copied());
    to.column(n, t.trips_after.iter().copied());
    to.column(n, t.departures_before.iter().copied());
    to.column(n, t.departures_after.iter().copied());
}

/// Read the section of the summary of the scenarios. An error unless
/// each row names a modification this version makes, with a factor
/// where it has one.
pub(crate) fn load_scenario(from: &mut Source) -> Read<crate::TransitScenarioSummary> {
    let kind = from.strings_any("scenario")?;
    let n = kind.len();
    let route_id = from.strings(n, "scenario")?;
    let has_factor = from.bools(n, "scenario")?;
    let factor: Vec<f64> = from.vec_of(n, "scenario")?;
    let patterns: Vec<u32> = from.vec_of(n, "scenario")?;
    let stops_added: Vec<u32> = from.vec_of(n, "scenario")?;
    let trips_before: Vec<u32> = from.vec_of(n, "scenario")?;
    let trips_after: Vec<u32> = from.vec_of(n, "scenario")?;
    let departures_before: Vec<u64> = from.vec_of(n, "scenario")?;
    let departures_after: Vec<u64> = from.vec_of(n, "scenario")?;
    from.end()?;
    for (k, name) in kind.iter().enumerate() {
        let with_factor = match name.as_str() {
            "scale_frequency" | "adjust_speed" => true,
            "remove_trips" | "add_stops" | "add_route" | "reroute" => false,
            other => return Err(format!("scenario: a modification named '{other}'")),
        };
        let valid = factor[k].is_finite() && factor[k] > 0.0;
        if has_factor[k] != with_factor
            || (with_factor && !valid)
            || (!with_factor && factor[k] != 0.0)
        {
            return Err("scenario: a factor that is not that of its modification".to_string());
        }
    }
    Ok(crate::TransitScenarioSummary {
        modification: (1..=n as u32).collect(),
        kind,
        route_id,
        factor: factor
            .into_iter()
            .zip(has_factor)
            .map(|(f, has)| has.then_some(f))
            .collect(),
        patterns,
        stops_added,
        trips_before,
        trips_after,
        departures_before,
        departures_after,
    })
}

#[cfg(test)]
mod tests {
    use crate::{build_from_bytes, BuildOptions, Network};

    #[test]
    fn inconsistent_feed_reports_never_publish_false_import_counts() {
        let graph = build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[
                (
                    "a.zip",
                    include_bytes!("../../../../tests/fixtures/fixture.zip"),
                ),
                (
                    "b.zip",
                    include_bytes!("../../../../tests/fixtures/fixture.zip"),
                ),
            ],
            &BuildOptions::default(),
        )
        .unwrap();
        let rejects = |layer| {
            Network::from_bytes(&graph.derived(layer, graph.scenario().clone()).to_bytes()).is_err()
        };
        let mut layer = graph.layer().clone();
        layer.feed_reports.pop();
        assert!(rejects(layer));
        let mut layer = graph.layer().clone();
        layer.feed_reports[0].dropped_trips.negative_time = 1;
        layer.dropped_trips.no_stop_times = 1;
        assert!(rejects(layer));
        let mut layer = graph.layer().clone();
        layer.feed_reports[0].dropped_trips.unknown_stop = usize::MAX;
        layer.feed_reports[1].dropped_trips.unknown_stop = 1;
        assert!(rejects(layer));
        let mut layer = graph.layer().clone();
        layer.dropped_trips.unknown_stop = usize::MAX;
        layer.dropped_trips.negative_time = 1;
        layer.feed_reports[0].dropped_trips = layer.dropped_trips;
        assert!(rejects(layer));
    }

    #[test]
    fn read_arrival_relative_frequency_clocks_once_and_reject_corrupt_offsets() {
        let graph = build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "line.zip",
                include_bytes!("../../../../tests/fixtures/frequency_dwell.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let as_saved = |arrival, departure, last| {
            let mut layer = graph.layer().clone();
            let trip = &mut layer.patterns[0].trips[0];
            trip.times.set(0, arrival, departure);
            trip.times.set(1, last, last);
            graph.derived(layer, graph.scenario().clone()).to_bytes()
        };
        let original = graph.to_bytes();
        let prior = as_saved(0, 120, 720);
        assert_ne!(original, prior);
        let upgraded = Network::from_bytes(&prior).unwrap().to_bytes();
        assert_eq!(upgraded, original);
        assert_eq!(Network::from_bytes(&upgraded).unwrap().to_bytes(), original);
        assert!(Network::from_bytes(&as_saved(1, 120, 720)).is_err());
        assert!(Network::from_bytes(&as_saved(0, 120, i32::MIN)).is_err());
    }
}
