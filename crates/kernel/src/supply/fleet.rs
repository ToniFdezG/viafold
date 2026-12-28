//! Assign vehicles in departure order across the entire selected service
//! date. Published blocks are scoped by feed and can cross route boundaries.
//! Vehicles without a block are pooled by line and arrival terminal.
use super::{add_count, invalid, layer, visit, Result, Series};
use crate::{CancelToken, Network, RouteSelection};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

mod continuity;
mod order;
mod stats;
mod terminals;
mod turn;
use stats::Stats;

/// Optional series of in-service vehicle counts at service-clock instants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceGrid {
    /// First instant in seconds, inclusive.
    pub start_s: i32,
    /// Exclusive end in seconds.
    pub end_s: i32,
    /// Positive separation in seconds.
    pub step_s: u32,
}

impl ServiceGrid {
    fn before(self, time: i32) -> usize {
        let elapsed = (i64::from(time.min(self.end_s)) - i64::from(self.start_s)).max(0) as u64;
        elapsed.div_ceil(u64::from(self.step_s)) as usize
    }
    fn len(self) -> usize {
        self.before(self.end_s)
    }
}

/// Options for [transit_vehicles].
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct VehiclesParams {
    /// Minimum turnaround for inferred chains in seconds. Block times are authoritative.
    pub layover_s: u32,
    /// Terminal grouping radius in metres. Zero requires identical stop IDs.
    pub terminal_radius_m: f64,
    /// Optional samples. At most one million values across summaries.
    pub grid: Option<ServiceGrid>,
    /// Evaluate only selected lines, including when chaining a block.
    pub routes: Option<RouteSelection>,
    /// Cooperative cancellation.
    pub cancel: CancelToken,
}

/// One scheduled or assumed trip. Vehicle numbers start at one and are
/// local to this call. Frequency templates can contribute several runs.
#[derive(Debug, Clone, Copy)]
pub struct VehicleRun<'a> {
    /// Route namespace.
    pub feed: Option<&'a str>,
    /// GTFS route ID.
    pub route: &'a str,
    /// Original trip ID or template ID.
    pub trip: &'a str,
    /// GTFS block ID when the assignment followed an explicit block.
    pub block: Option<&'a str>,
    /// True if an explicit same-vehicle link supplied the previous run.
    pub linked: bool,
    /// Vehicle number in this result.
    pub vehicle: u32,
    /// One-based trip order for the vehicle across routes.
    pub order: u32,
    /// First stop ID, without the feed prefix.
    pub from: &'a str,
    /// Last stop ID, without the feed prefix.
    pub to: &'a str,
    /// First stop departure in service seconds.
    pub departure_s: i32,
    /// Last stop arrival in service seconds.
    pub arrival_s: i32,
    /// A non-exact frequency template supplied the departure.
    pub headway_only: bool,
    /// An endpoint or departure is estimated or qualified.
    pub estimated: bool,
}

/// Per-route totals followed by a network total. A shared vehicle may
/// serve several routes. Count that vehicle only once in the network total.
#[derive(Debug, Clone, PartialEq)]
pub struct FleetSummary<'a> {
    /// Route namespace when present.
    pub feed: Option<&'a str>,
    /// GTFS route ID, absent on the network total.
    pub route: Option<&'a str>,
    /// Departures in this group.
    pub trips: u32,
    /// Trips using a non-exact frequency period.
    pub headway_only: u32,
    /// Estimated or qualified trips.
    pub estimated: u32,
    /// Trips whose first departure and last arrival are simultaneous.
    pub zero_duration: u32,
    /// Trip starts reserved by explicit same-vehicle links.
    pub linked: u32,
    /// Distinct vehicle numbers.
    pub vehicles: u32,
    /// Largest number simultaneously running a trip.
    pub peak: u32,
    /// First second with that concurrency. None for no positive-duration trips.
    pub peak_s: Option<i32>,
    /// Running time, excluding layovers.
    pub running_s: u64,
    /// Idle time preceding a trip on this route, including changes of route.
    pub idle_s: u64,
    /// Extra vehicles required by overlapping scheduled trips within a block.
    pub conflicts: u32,
    /// Time axis of the counts, if requested.
    pub grid: Option<ServiceGrid>,
    /// Trips in progress at each grid instant. Departures included, arrivals excluded.
    pub in_service: Vec<u32>,
}

// Each queue is ordered by the time at which a vehicle becomes available,
// then by its number. Keep the chain position with the vehicle.
type Pool = BinaryHeap<Reverse<(i32, u32, u32)>>;

fn reuse(pool: &mut Pool, start: i32, layover: u32) -> Option<(i32, u32, u32)> {
    let Reverse((at, _, _)) = pool.peek()?;
    (i64::from(*at) + i64::from(layover) <= i64::from(start)).then(|| pool.pop().unwrap().0)
}

/// Stream assignments in departure order and compute exact peaks and
/// optional time series. Only one pending departure per template period
/// is queued. Discard streamed runs if the call fails.
pub fn transit_vehicles<'a>(
    graph: &'a Network,
    date: u32,
    params: &VehiclesParams,
    mut emit: impl FnMut(VehicleRun<'a>) -> Result<()>,
) -> Result<super::ServiceReport<FleetSummary<'a>>> {
    let layer = layer(graph)?;
    let cancel = &params.cancel;
    if !params.terminal_radius_m.is_finite() || params.terminal_radius_m < 0. {
        return Err(invalid("terminal radius must be finite and nonnegative"));
    }
    if params
        .grid
        .is_some_and(|g| g.step_s == 0 || g.start_s >= g.end_s)
    {
        return Err(invalid(
            "expected a nonempty service interval and positive step",
        ));
    }
    let mut count = 0;
    let mut runs = Vec::<Series>::new();
    let mut routes = BTreeMap::new();
    let excluded_single_calls = visit(layer, date, params.routes.as_ref(), cancel, |s| {
        add_count(&mut count, s.count)?;
        routes
            .entry(layer.pattern_route[s.pattern as usize])
            .or_insert(s.pattern);
        runs.push(s);
        Ok(())
    })?;
    if params
        .grid
        .is_some_and(|g| g.len().saturating_mul(routes.len() + 1) > 1_000_000)
    {
        return Err(invalid(
            "fleet exceeds one million samples, use a larger step or a shorter interval",
        ));
    }
    let terminals = terminals::groups(layer, &runs, params.terminal_radius_m, cancel)?;
    let mut waiting = turn::Terminals::new(layer, &runs, &terminals, params.layover_s);
    let mut slots = vec![0u32; layer.routes.len()];
    let mut stats = Vec::with_capacity(routes.len());
    for (&r, &pattern) in &routes {
        slots[r as usize] = stats.len() as u32;
        stats.push((pattern, Stats::new(params.grid)));
    }
    let mut network = Stats::new(params.grid);
    network.prepare_peak(&runs, count);
    let mut blocks = HashMap::<_, Pool>::new();
    let links = continuity::links(layer, date, &runs);
    let mut reserved = HashMap::new();
    let mut vehicles = 0;
    for (dep, idx) in order::departures(&runs) {
        cancel.check()?;
        let s = runs[idx];
        let arr = dep + s.running;
        let pat = &layer.patterns[s.pattern as usize];
        let trip = &pat.trips[s.trip as usize];
        let route = layer.pattern_route[s.pattern as usize];
        let (Some(&from), Some(&to)) = (pat.stops.first(), pat.stops.last()) else {
            return Err(invalid("vehicle run without a terminal"));
        };
        let feed = layer.route_key(pat).map(|key| key.0);
        // A frequency row can stand for multiple distinct vehicles.
        let block = trip
            .block_id
            .as_deref()
            .filter(|id| !id.is_empty() && !trip.is_frequency());
        let key = (s.pattern, s.trip);
        let mut conflict = false;
        let incoming = reserved.remove(&key);
        let (available, destination) = if let Some(id) = block {
            let pool = blocks.entry((feed, id)).or_default();
            let available = reuse(pool, dep, 0);
            conflict = available.is_none() && !pool.is_empty();
            (available, Some(pool))
        } else {
            let available = incoming.or_else(|| waiting.take(s.pattern as usize, dep));
            (available, None)
        };
        let (previous, vehicle, order) = available.unwrap_or_else(|| {
            vehicles += 1;
            (dep, vehicles, 0)
        });
        let order = order + 1;
        let next = (arr, vehicle, order);
        if let Some(pool) = destination {
            pool.push(Reverse(next));
        } else if let Some(&target) = links.get(&key) {
            reserved.insert(target, next);
        } else {
            waiting.park(s.pattern as usize, next);
        }
        let name = |stop: u32| {
            let scoped = layer.stop_ids[stop as usize].as_str();
            scoped.split_once(':').map_or(scoped, |k| k.1)
        };
        let record = VehicleRun {
            feed,
            route: &pat.route_id,
            trip: &trip.trip_id,
            block,
            linked: incoming.is_some(),
            vehicle,
            order,
            from: name(from),
            to: name(to),
            departure_s: dep,
            arrival_s: arr,
            headway_only: s.headway_only,
            estimated: s.estimated,
        };
        let idle = (i64::from(dep) - i64::from(previous)) as u64;
        let group = &mut stats[slots[route as usize] as usize].1;
        group.include(&record, idle, conflict);
        group.count_vehicle(&record, !links.is_empty());
        network.include(&record, idle, conflict);
        emit(record)?;
    }
    debug_assert!(reserved.is_empty());
    let mut result = Vec::with_capacity(routes.len() + 1);
    for (pattern, group) in stats {
        cancel.check()?;
        let p = &layer.patterns[pattern as usize];
        let feed = layer.route_key(p).map(|k| k.0);
        let unique = group.unique();
        result.push(group.finish(feed, Some(&p.route_id), unique));
    }
    result.push(network.finish(None, None, vehicles));
    cancel.check()?;
    Ok(super::ServiceReport {
        rows: result,
        excluded_single_calls,
    })
}
