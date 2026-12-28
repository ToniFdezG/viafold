// Quantile and cycle definitions adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Headways, vehicle work and service levels in disjoint departure bands.
use super::{add_count, invalid, layer, visit, Result, Series};
use crate::{CancelToken, Network, RouteSelection};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

/// Group departures using the source pattern or line identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SupplyBy {
    /// Separate missing directions from directions zero and one.
    #[default]
    RouteDirection,
    /// Pool all directions of each route. No directional cycle estimate.
    Route,
    /// Keep each stop pattern distinct.
    Pattern,
}

/// Options for [transit_supply].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SupplyParams {
    /// Disjoint half-open service-second intervals. Empty includes the entire date.
    pub time_bands: Vec<(i32, i32)>,
    /// Grouping inside each interval.
    pub by: SupplyBy,
    /// Seconds to allow at each terminal when estimating cycle time.
    pub layover_s: u32,
    /// Optional per-feed route selection.
    pub routes: Option<RouteSelection>,
    /// Cooperative cancellation.
    pub cancel: CancelToken,
}

impl Default for SupplyParams {
    fn default() -> Self {
        Self {
            time_bands: Vec::new(),
            by: SupplyBy::default(),
            layover_s: 600,
            routes: None,
            cancel: CancelToken::new(),
        }
    }
}

/// One nonempty group. Borrowed names keep heap use independent of ID length.
#[derive(Clone, Debug, PartialEq)]
pub struct SupplyRow<'a> {
    /// Feed namespace. A synthetic route may have no feed.
    pub feed: Option<&'a str>,
    /// GTFS route ID.
    pub route: &'a str,
    /// Public line label when present.
    pub short_name: Option<&'a str>,
    /// GTFS route type.
    pub route_type: i32,
    /// Direction in a directional report. Missing directions form a separate group.
    pub direction: Option<u8>,
    /// Zero-based graph pattern when grouping by pattern.
    pub pattern: Option<u32>,
    /// Zero-based index of the requested interval.
    pub band: usize,
    /// Inclusive band start in service seconds.
    pub start_s: i32,
    /// Exclusive band end in service seconds.
    pub end_s: i32,
    /// Departures by first stop, including each implied frequency occurrence.
    pub trips: u32,
    /// Departures inferred from a non-exact frequency period.
    pub headway_only: u32,
    /// Departures with a qualified endpoint or a non-exact period.
    pub estimated: u32,
    /// Trips with at least two calls and zero elapsed running seconds.
    pub zero_duration: u32,
    /// First departure second.
    pub first_s: i32,
    /// Last departure second.
    pub last_s: i32,
    /// Mean gap in seconds. Absent for a single departure.
    pub mean_headway_s: Option<f64>,
    /// Largest gap in seconds. Simultaneous departures have zero gap.
    pub max_headway_s: Option<i64>,
    /// Tenth, fiftieth and ninetieth percentiles of running seconds.
    pub running_s: [f64; 3],
    /// Mean trip length in metres, absent if any pattern lacks a distance.
    pub mean_distance_m: Option<f64>,
    /// Mean trip length divided by median running time, in kilometres per hour.
    pub speed_kmh: Option<f64>,
    /// Sum of elapsed running times in hours.
    pub vehicle_hours: f64,
    /// Sum of trip lengths in kilometres.
    pub vehicle_km: Option<f64>,
    /// Round trip using median times and two layovers.
    pub cycle_s: Option<f64>,
    /// True when no opposite direction was available for that estimate.
    pub assumed_return: Option<bool>,
    /// Ceiling of cycle divided by positive mean headway.
    pub vehicles: Option<u64>,
}

#[derive(Default)]
struct Group {
    trips: u32,
    estimated: u32,
    headways: u32,
    running: Vec<(i32, u32)>,
    // Scheduled trips need just one clock. Retain frequency runs as ranges.
    starts: Vec<i32>,
    intervals: Vec<(i32, i32, u32)>,
    patterns: BTreeMap<u32, u32>,
}

impl Group {
    fn add(&mut self, s: Series) {
        self.trips += s.count;
        self.estimated += u32::from(s.estimated) * s.count;
        self.headways += u32::from(s.headway_only) * s.count;
        self.running.push((s.running, s.count));
        *self.patterns.entry(s.pattern).or_default() += s.count;
        if s.count == 1 {
            self.starts.push(s.first);
        } else {
            self.intervals.push((s.first, s.step, s.count));
        }
    }

    // After prefix accumulation, the final zero-second rank gives the
    // total number of simultaneous runs.
    fn zero_duration(&self) -> u32 {
        let n = self.running.partition_point(|r| r.0 == 0);
        n.checked_sub(1).map_or(0, |i| self.running[i].1)
    }

    fn timing(&mut self) -> ([f64; 3], i64) {
        // Use the two adjacent ranks at integral n*p, otherwise ceil(n*p).
        // Counts give the same order statistics as expanded frequency trips.
        self.running.sort_unstable_by_key(|r| r.0);
        let mut total = 0;
        let mut prefix = 0;
        for (t, n) in &mut self.running {
            total += i64::from(*t) * i64::from(*n);
            prefix += *n;
            *n = prefix;
        }
        let rank =
            |i: u32| f64::from(self.running[self.running.partition_point(|&(_, end)| end <= i)].0);
        let q = [1, 5, 9].map(|k| {
            let x = k * self.trips;
            (rank((x - 1) / 10) + rank(x / 10)) / 2.
        });
        (q, total)
    }

    fn departures(&mut self, cancel: &CancelToken) -> Result<(i32, i32, Option<i64>)> {
        self.starts.sort_unstable();
        let mut first = None;
        let mut last = None;
        let mut gap = None;
        let mut take = |clock: i32, end: i32, inside: i64| {
            first.get_or_insert(clock);
            if let Some(t) = last.replace(end) {
                gap = Some(gap.unwrap_or(0).max(i64::from(clock) - i64::from(t)));
            }
            if inside > 0 {
                gap = Some(gap.unwrap_or(0).max(inside));
            }
        };
        // Merge only overlapping periods. Consume every uninterrupted
        // arithmetic sequence using its endpoints and its step.
        // Duplicate periods change the mean and total work, but cannot
        // enlarge the maximum gap. Keep just the longest for a shared
        // first departure and step, even if a band clipped their ends.
        self.intervals
            .sort_unstable_by_key(|&(t, step, n)| (t, step, Reverse(n)));
        self.intervals.dedup_by_key(|r| (r.0, r.1));
        let mut queue: BinaryHeap<_> = self.intervals.drain(..).map(Reverse).collect();
        let mut points = self.starts.iter().copied().peekable();
        while let Some(Reverse((start, step, count))) = queue.pop() {
            cancel.check()?;
            while points.peek().is_some_and(|&x| x <= start) {
                let t = points.next().unwrap();
                take(t, t, 0);
            }
            let bound = points
                .peek()
                .copied()
                .into_iter()
                .chain(queue.peek().map(|Reverse((t, _, _))| *t))
                .min();
            let n = bound.map_or(count, |limit| {
                ((i64::from(limit) - i64::from(start)) / i64::from(step) + 1).min(i64::from(count))
                    as u32
            });
            let at = |i: u32| (i64::from(start) + i64::from(i) * i64::from(step)) as i32;
            // Do not skip intermediate gaps in the max calculation. The
            // gap within a run is constant even for very dense service.
            take(start, at(n - 1), if n > 1 { i64::from(step) } else { 0 });
            if n < count {
                queue.push(Reverse((at(n), step, count - n)));
            }
        }
        for t in points {
            take(t, t, 0);
        }
        Ok((first.unwrap(), last.unwrap(), gap))
    }
}

fn bands(input: &[(i32, i32)]) -> Result<Vec<(i32, i32, usize)>> {
    let mut sorted: Vec<_> = input
        .iter()
        .enumerate()
        .map(|(i, &(s, e))| (s, e, i))
        .collect();
    sorted.sort_unstable();
    if sorted.iter().any(|&(s, e, _)| s >= e) || sorted.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(invalid("supply bands must be nonempty and disjoint"));
    }
    Ok(sorted)
}

type Key = (u32, Option<u8>, usize);

/// Summarize departures on one GTFS service date. A frequency period
/// contributes departures strictly before its end. At most five million
/// occurrences may contribute. Empty intervals emit no rows.
pub fn transit_supply<'a>(
    network: &'a Network,
    date: u32,
    params: &SupplyParams,
) -> Result<super::ServiceReport<SupplyRow<'a>>> {
    let layer = layer(network)?;
    params.cancel.check()?;
    let sorted = bands(&params.time_bands)?;
    let mut groups = BTreeMap::<Key, Group>::new();
    let mut earliest = 0;
    let mut latest = 0;
    let mut count = 0;
    let excluded_single_calls = visit(
        layer,
        date,
        params.routes.as_ref(),
        &params.cancel,
        |series| {
            let p = series.pattern as usize;
            let route = layer.pattern_route[p];
            let trip = &layer.patterns[p].trips[series.trip as usize];
            let (id, dir) = match params.by {
                SupplyBy::Pattern => (series.pattern, None),
                SupplyBy::Route => (route, None),
                SupplyBy::RouteDirection => (route, trip.direction_id),
            };
            let mut add = |band, s: Series| -> Result<()> {
                add_count(&mut count, s.count)?;
                groups.entry((id, dir, band)).or_default().add(s);
                if groups.len() > 131_072 {
                    return Err(invalid("supply exceeds 131072 groups, narrow the request"));
                }
                Ok(())
            };
            if sorted.is_empty() {
                earliest = earliest.min(series.first);
                latest = latest.max(series.last());
                return add(0, series);
            }
            let i = sorted.partition_point(|&(_, end, _)| end <= series.first);
            for (j, &(start, end, band)) in sorted[i..].iter().enumerate() {
                if j % 1024 == 0 {
                    params.cancel.check()?;
                }
                if start > series.last() {
                    break;
                }
                if let Some(s) = series.clip(start, end) {
                    add(band, s)?;
                }
            }
            Ok(())
        },
    )?;
    let day_start = (i64::from(earliest).div_euclid(3600) * 3600).max(i64::from(i32::MIN)) as i32;
    let day_end = i32::try_from(((i64::from(latest) / 3600 + 1) * 3600).max(86400))
        .map_err(|_| invalid("service day exceeds the clock range"))?;
    let mut lengths = network.lengths.query(network, layer);
    let mut index = BTreeMap::new();
    let mut out = Vec::with_capacity(groups.len());
    for (key, mut group) in groups {
        params.cancel.check()?;
        let (id, direction, band) = key;
        let pattern = *group.patterns.first_key_value().unwrap().0;
        let p = &layer.patterns[pattern as usize];
        let r = &layer.routes[layer.pattern_route[pattern as usize] as usize];
        let (running_s, seconds) = group.timing();
        let (first_s, last_s, max_headway_s) = group.departures(&params.cancel)?;
        let trips = group.trips;
        let length = group.patterns.iter().try_fold(0f64, |sum, (&p, &n)| {
            let d = lengths.metres(p);
            d.map(|m| sum + m * f64::from(n))
        });
        let mean_distance_m = if group.patterns.len() == 1 {
            lengths.metres(pattern)
        } else {
            length.map(|d| d / f64::from(trips))
        };
        let (start_s, end_s) = params
            .time_bands
            .get(band)
            .copied()
            .unwrap_or((day_start, day_end));
        index.insert(key, out.len());
        out.push(SupplyRow {
            feed: layer.route_key(p).map(|key| key.0),
            route: &r.route_id,
            short_name: r.short_name.as_deref(),
            route_type: p.route_type,
            direction,
            pattern: (params.by == SupplyBy::Pattern).then_some(id),
            band,
            start_s,
            end_s,
            trips,
            headway_only: group.headways,
            estimated: group.estimated,
            zero_duration: group.zero_duration(),
            first_s,
            last_s,
            mean_headway_s: (trips >= 2)
                .then(|| (f64::from(last_s) - f64::from(first_s)) / f64::from(trips - 1)),
            max_headway_s,
            running_s,
            mean_distance_m,
            speed_kmh: mean_distance_m
                .filter(|_| running_s[1] > 0.)
                .map(|d| d / running_s[1] * 3.6),
            vehicle_hours: seconds as f64 / 3600.,
            vehicle_km: length.map(|m| m / 1000.),
            cycle_s: None,
            assumed_return: None,
            vehicles: None,
        });
    }
    if params.by != SupplyBy::Route {
        for (&(id, dir, band), &i) in &index {
            let other = dir
                .and_then(|d| 1u8.checked_sub(d))
                .and_then(|d| index.get(&(id, Some(d), band)))
                .copied();
            let cycle = out[i].running_s[1]
                + out[other.unwrap_or(i)].running_s[1]
                + 2. * f64::from(params.layover_s);
            let row = &mut out[i];
            row.assumed_return = Some(other.is_none());
            row.cycle_s = Some(cycle);
            if row.trips > 1 && row.last_s > row.first_s {
                let numerator = (cycle * 2.) as u128 * u128::from(row.trips - 1);
                let denominator = ((i64::from(row.last_s) - i64::from(row.first_s)) * 2) as u128;
                row.vehicles = Some(numerator.div_ceil(denominator) as u64);
            }
        }
    }
    params.cancel.check()?;
    Ok(super::ServiceReport {
        rows: out,
        excluded_single_calls,
    })
}

#[cfg(test)]
mod tests;
