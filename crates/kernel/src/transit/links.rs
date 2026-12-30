//! Explicit GTFS through services. Stop indices scope the two opaque trip
//! IDs to one feed. Resolve each pair again after calendar and vehicle
//! updates. Neither a shared block nor a matching stop proves continuity.
use super::layer::{FrequencyEntry, TransitLayer};
use crate::gtfs::feed::{Feed, Trip};
use crate::saved::io::{all_below, Read, Sink, Source};
use crate::transit::{PATTERNS_PER_CHECK, RECORDS_PER_CHECK};
use crate::{CancelToken, RouteError};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
struct Pair {
    stops: [u32; 2],
    ids: [String; 2],
    next_day: bool,
    reboard: bool,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Links {
    pairs: Vec<Pair>,
    pub unsupported: u64,
}

impl Links {
    pub fn counts(&self) -> (usize, usize) {
        let n = self.pairs.iter().filter(|x| x.reboard).count();
        (self.pairs.len() - n, n)
    }

    pub fn add(
        &mut self,
        feed: &Feed,
        stop_rows: &[u32],
        trips: &BTreeMap<&str, &Trip>,
        freqs: &HashMap<&str, Vec<FrequencyEntry>>,
    ) -> Result<(), String> {
        for row in feed.connections.iter().filter(|r| matches!(r.kind, 4 | 5)) {
            let mut ends = [0; 2];
            let mut clock = [0; 2];
            let mut template = false;
            for k in 0..2 {
                let id = row.trips[k].as_str();
                if id.is_empty() {
                    return Err("linked trips require from_trip_id and to_trip_id".into());
                }
                let trip = trips.get(id).ok_or("linked trip does not exist")?;
                let route = row.routes[k].as_str();
                if !route.is_empty() && trip.route_id.as_deref() != Some(route) {
                    return Err("linked route does not match trip".into());
                }
                template |= freqs.contains_key(id);
                let calls = feed.stop_times.get(id).ok_or("linked trip has no calls")?;
                let call = if k == 0 { calls.last() } else { calls.first() }
                    .ok_or("missing terminal call")?;
                let stop = feed
                    .stops
                    .get(call.stop_row)
                    .ok_or("linked trip has unknown endpoint")?;
                let selector = &row.stops[k];
                if !selector.is_empty()
                    && selector != &stop.stop_id
                    && selector != &stop.parent_station
                {
                    return Err("linked stop does not match the terminal call".into());
                }
                ends[k] = stop_rows[call.stop_row];
                clock[k] = if k == 0 {
                    call.arrival.or(call.departure)
                } else {
                    call.departure.or(call.arrival)
                }
                .ok_or("missing linked trip endpoint time")?;
            }
            if template {
                // Template IDs alone cannot name a particular vehicle.
                self.unsupported += 1;
                continue;
            }
            self.pairs.push(Pair {
                stops: ends,
                ids: row.trips.clone(),
                next_day: clock[0] > clock[1],
                reboard: row.kind == 5,
            });
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        self.pairs
            .sort_unstable_by(|a, b| (a.stops, &a.ids).cmp(&(b.stops, &b.ids)));
        if self
            .pairs
            .windows(2)
            .any(|p| p[0].stops == p[1].stops && p[0].ids == p[1].ids)
        {
            return Err("duplicate linked trip selector".into());
        }
        if self
            .pairs
            .iter()
            .any(|r| r.ids.iter().any(String::is_empty) || (!r.next_day && r.ids[0] == r.ids[1]))
        {
            return Err("invalid linked trip identity".into());
        }
        Ok(())
    }

    pub fn save(&self, to: &mut Sink) {
        to.u64(self.unsupported);
        let n = self.pairs.len();
        for k in 0..2 {
            to.column(n, self.pairs.iter().map(|r| r.stops[k]));
            to.strings(n, self.pairs.iter().map(|r| r.ids[k].as_str()));
        }
        to.bools(n, self.pairs.iter().map(|r| r.next_day));
        to.bools(n, self.pairs.iter().map(|r| r.reboard));
    }

    pub fn load(src: &mut Source, ids: &[String]) -> Read<Self> {
        let unsupported = src.u64()?;
        let a: Vec<u32> = src.vec()?;
        let n = a.len();
        all_below(&a, ids.len(), "arriving stops")?;
        let ta = src.strings(n, "arriving trips")?;
        let b: Vec<u32> = src.vec_of(n, "departing stops")?;
        all_below(&b, ids.len(), "departing stops")?;
        let tb = src.strings(n, "departing trips")?;
        let next = src.bools(n, "service day changes")?;
        let reboard = src.bools(n, "mandatory alighting")?;
        let feed = |i: u32| ids[i as usize].split_once(':').map(|x| x.0);
        let mut pairs = Vec::with_capacity(n);
        for (i, (from, to)) in ta.into_iter().zip(tb).enumerate() {
            if feed(a[i]).is_none() || feed(a[i]) != feed(b[i]) {
                return Err("linked trips must have the same feed".into());
            }
            pairs.push(Pair {
                stops: [a[i], b[i]],
                ids: [from, to],
                next_day: next[i],
                reboard: reboard[i],
            });
        }
        Ok(Self { pairs, unsupported })
    }
}

/// A scheduled vehicle on the current query clock, by pattern and trip.
pub(crate) type Vehicle = (u32, u32);

/// Sparse and deterministic. No all-pairs expansion of chains or branches.
#[derive(Default, Debug)]
pub(crate) struct Runs {
    next: Vec<(Vehicle, Vehicle)>,
    previous: Vec<(u32, u32)>,
    // Sort references to dated edges only if a deadline needs them.
    incoming: std::sync::OnceLock<Box<[usize]>>,
}

impl Runs {
    pub fn new(
        layer: &TransitLayer,
        allowed: &[bool],
        active: &[bool],
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        Self::collect(layer, allowed, active, true, cancel)
    }

    /// Vehicle accounting considers all trips, including vehicles a
    /// passenger profile cannot board. Keep the same temporal validation.
    pub(crate) fn for_fleet(
        layer: &TransitLayer,
        allowed: &[bool],
        active: &[bool],
        cancel: &CancelToken,
    ) -> Result<Vec<(Vehicle, Vehicle)>, RouteError> {
        Ok(Self::collect(layer, allowed, active, false, cancel)?.next)
    }

    fn collect(
        layer: &TransitLayer,
        allowed: &[bool],
        active: &[bool],
        passengers: bool,
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        cancel.check()?;
        let rules = &layer.changes.links.pairs;
        if rules.is_empty() {
            return Ok(Self::default());
        }
        let mut wanted = HashSet::new();
        for rules in rules.chunks(RECORDS_PER_CHECK) {
            cancel.check()?;
            wanted.extend(
                rules
                    .iter()
                    .filter(|r| !r.reboard)
                    .flat_map(|r| r.ids.iter().map(String::as_str)),
            );
        }
        if wanted.is_empty() {
            return Ok(Self::default());
        }
        let mut calls = HashMap::new();
        // One block per civil date. A DST boundary changes elapsed seconds,
        // never the requirement that the two service dates be consecutive.
        let mut days = vec![0];
        days.extend(layer.window_days.iter().map(|&(_, d)| d));
        for (pi, pat) in layer.patterns.iter().enumerate() {
            cancel.check_every(pi, PATTERNS_PER_CHECK)?;
            if !allowed[pi] || pat.stops.len() < 2 {
                continue;
            }
            let day = days[layer.window_days.partition_point(|&(start, _)| start <= pi)];
            for (ti, t) in pat.trips.iter().enumerate() {
                cancel.check_every(ti, RECORDS_PER_CHECK)?;
                if !active[t.service as usize]
                    || t.arrivals().len() != pat.stops.len()
                    || t.departures().len() != pat.stops.len()
                    || t.is_frequency()
                    || (passengers && !layer.paths.profile.permits(t.wheelchair))
                    || !wanted.contains(t.trip_id.as_ref())
                {
                    continue;
                }
                let vehicle = (pi as u32, ti as u32);
                // Only a unique endpoint of an active trip can supply a link.
                for (side, pos) in [(0, pat.stops.len() - 1), (1, 0)] {
                    calls
                        .entry((day, side, pat.stops[pos], t.trip_id.as_ref()))
                        .and_modify(|v| *v = None)
                        .or_insert(Some(vehicle));
                }
            }
        }
        let mut next = Vec::new();
        let mut previous = Vec::new();
        for (index, r) in rules.iter().enumerate() {
            cancel.check_every(index, RECORDS_PER_CHECK)?;
            if r.reboard {
                continue;
            }
            for &day in &days {
                let later = day + i64::from(r.next_day);
                let Some(&Some((p, t))) = calls.get(&(day, 0, r.stops[0], r.ids[0].as_str()))
                else {
                    continue;
                };
                let Some(&Some((q, u))) = calls.get(&(later, 1, r.stops[1], r.ids[1].as_str()))
                else {
                    continue;
                };
                let source = &layer.patterns[p as usize].trips[t as usize];
                let target = &layer.patterns[q as usize].trips[u as usize];
                // A late incoming vehicle cannot meet a departure in the past.
                // Never infer an extra day or a hold from a real-time update.
                if source
                    .arrivals()
                    .last()
                    .is_some_and(|&a| a <= target.departures()[0])
                {
                    next.push(((p, t), (q, u)));
                    if passengers {
                        previous.push((q, p));
                    }
                }
            }
        }
        cancel.check()?;
        next.sort_unstable();
        previous.sort_unstable();
        previous.dedup();
        cancel.check()?;
        Ok(Self {
            next,
            previous,
            incoming: Default::default(),
        })
    }

    pub fn payload(&self) -> usize {
        self.next.capacity() * size_of::<(Vehicle, Vehicle)>()
            + self.previous.capacity() * size_of::<(u32, u32)>()
            // Charge the maximum lazy payload before cache admission.
            + self.next.len() * size_of::<usize>()
    }

    pub fn starts(&self, p: u32) -> impl Iterator<Item = u32> + '_ {
        let start = self.next.partition_point(|&((x, _), _)| x < p);
        let end = self.next.partition_point(|&((x, _), _)| x <= p);
        self.next[start..end].chunk_by(|a, b| a.0 == b.0).map(|g| {
            let ((_, t), _) = g[0];
            t
        })
    }

    pub fn sources(&self) -> impl Iterator<Item = u32> + '_ {
        self.next.iter().map(|&((p, _), _)| p)
    }

    pub fn previous(&self, p: u32) -> impl Iterator<Item = u32> + '_ {
        let start = self.previous.partition_point(|&(x, _)| x < p);
        self.previous[start..]
            .iter()
            .take_while(move |&&(q, _)| q == p)
            .map(|&(_, q)| q)
    }

    fn incoming(&self) -> &[usize] {
        self.incoming.get_or_init(|| {
            let mut ids: Vec<_> = (0..self.next.len()).collect();
            ids.sort_unstable_by_key(|&i| (self.next[i].1, i));
            ids.into_boxed_slice()
        })
    }

    /// Dated vehicles in this pattern which can receive a through rider.
    pub fn receiving(&self, p: u32) -> impl Iterator<Item = Vehicle> + '_ {
        let edges = self.incoming();
        let pattern = |i: usize| {
            let (_, (target, _)) = self.next[i];
            target
        };
        let start = edges.partition_point(|&i| pattern(i) < p);
        let end = edges.partition_point(|&i| pattern(i) <= p);
        edges[start..end]
            .chunk_by(|&a, &b| self.next[a].1 == self.next[b].1)
            .map(|group| self.next[group[0]].1)
    }

    /// The actual earlier vehicles, with no expansion of branches or chains.
    pub fn before(&self, v: Vehicle) -> impl Iterator<Item = Vehicle> + '_ {
        let edges = self.incoming();
        let start = edges.partition_point(|&i| self.next[i].1 < v);
        edges[start..]
            .iter()
            .take_while(move |&&i| self.next[i].1 == v)
            .map(|&i| self.next[i].0)
    }

    pub fn continues(&self, v: Vehicle) -> bool {
        self.after(v).next().is_some()
    }

    fn after(&self, v: Vehicle) -> impl Iterator<Item = Vehicle> + '_ {
        let start = self.next.partition_point(|&(a, _)| a < v);
        self.next[start..]
            .iter()
            .take_while(move |&&(a, _)| a == v)
            .map(|&(_, b)| b)
    }

    /// The caller supplies one boarding. Once on a dated vehicle its
    /// downstream clocks, accumulated walk and boarding count are fixed.
    /// A merge can therefore be visited once, even in a zero-time cycle.
    pub fn walk<T: Clone>(
        &self,
        start: Vehicle,
        initial: T,
        mut visit: impl FnMut(Vehicle, T) -> Option<T>,
    ) {
        let Ok(()) = self.try_walk(start, initial, |v, p| {
            Ok::<_, std::convert::Infallible>(visit(v, p))
        });
    }

    pub fn try_walk<T: Clone, E>(
        &self,
        start: Vehicle,
        initial: T,
        mut visit: impl FnMut(Vehicle, T) -> Result<Option<T>, E>,
    ) -> Result<(), E> {
        // Most pairs have no further continuation. Do not allocate a
        // visited set or work queue for a single edge.
        let mut first = self.after(start);
        let Some(child) = first.next() else {
            return Ok(());
        };
        let (mut seen, mut queue) = if first.next().is_none() {
            if child == start {
                return Ok(());
            }
            let Some(parent) = visit(child, initial)? else {
                return Ok(());
            };
            (HashSet::from([start, child]), vec![(child, parent)])
        } else {
            (HashSet::from([start]), vec![(start, initial)])
        };
        while let Some((v, parent)) = queue.pop() {
            for next in self.after(v) {
                if seen.insert(next) {
                    if let Some(value) = visit(next, parent.clone())? {
                        queue.push((next, value));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_cannot_hide_a_dated_passenger_or_vehicle_link() {
        let net = crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "service.zip",
                include_bytes!("../../../../tests/fixtures/through.zip"),
            )],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let (layer, _) = net.transit_parts().unwrap();
        let active = vec![true; layer.services.len()];
        let allowed = vec![true; layer.patterns.len()];
        let stopped = CancelToken::new();
        stopped.cancel();
        assert!(matches!(
            Runs::new(layer, &allowed, &active, &stopped),
            Err(RouteError::Cancelled)
        ));
        assert_eq!(
            Runs::for_fleet(layer, &allowed, &active, &stopped),
            Err(RouteError::Cancelled)
        );
        let ready = CancelToken::new();
        let runs = Runs::new(layer, &allowed, &active, &ready).unwrap();
        assert!(!runs.next.is_empty());
        assert_eq!(
            Runs::for_fleet(layer, &allowed, &active, &ready).unwrap(),
            runs.next
        );
    }

    #[test]
    fn splits_merge_once_and_cycles_terminate() {
        let v = |p| (p, 0);
        let runs = Runs {
            next: vec![
                (v(0), v(1)),
                (v(1), v(2)),
                (v(1), v(3)),
                (v(2), v(4)),
                (v(3), v(4)),
                (v(4), v(0)),
            ],
            ..Runs::default()
        };
        let mut reached = vec![];
        runs.walk(v(0), 0, |node, n| {
            reached.push((node.0, n));
            Some(n + 1)
        });
        reached.sort_unstable();
        assert_eq!(reached, [(1, 0), (2, 1), (3, 1), (4, 2)]);
        assert_eq!(runs.starts(1).collect::<Vec<_>>(), [0]);
        assert_eq!(runs.starts(8).count(), 0);
        let charged = runs.payload();
        assert!(runs.incoming.get().is_none());
        assert_eq!(runs.receiving(4).collect::<Vec<_>>(), [v(4)]);
        assert_eq!(runs.before(v(4)).collect::<Vec<_>>(), [v(2), v(3)]);
        assert_eq!(runs.before(v(1)).collect::<Vec<_>>(), [v(0)]);
        assert_eq!(runs.before(v(0)).collect::<Vec<_>>(), [v(4)]);
        assert_eq!(runs.before((4, 1)).count(), 0);
        assert_eq!(runs.payload(), charged);
    }
}
