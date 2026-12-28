//! Exact peaks use the heap of running trips. A separate difference
//! array records optional reporting instants, independent of the peak.
use super::{FleetSummary, ServiceGrid, VehicleRun};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

#[derive(Default)]
pub(super) struct Stats {
    vehicles: HashSet<u32>,
    local: u32,
    events: Vec<i32>,
    base: i32,
    departures: u32,
    headways: u32,
    estimated: u32,
    linked: u32,
    instant: u32,
    peak: u32,
    peak_s: Option<i32>,
    conflicts: u32,
    running: u64,
    idle: u64,
    ends: BinaryHeap<Reverse<i32>>,
    grid: Option<ServiceGrid>,
    changes: Vec<i32>,
}

impl Stats {
    pub(super) fn new(grid: Option<ServiceGrid>) -> Self {
        Self {
            grid,
            changes: grid.map_or_else(Vec::new, |g| vec![0; g.len() + 1]),
            ..Self::default()
        }
    }

    // Dense service is faster to sweep in seconds, up to 2 MiB.
    // Sparse or long service clocks use the heap, including on each route.
    pub(super) fn prepare_peak(&mut self, runs: &[super::Series], count: u32) {
        let Some(start) = runs.iter().map(|s| s.first).min() else {
            return;
        };
        let end = runs.iter().map(|s| s.last() + s.running).max().unwrap();
        let n = i64::from(end) - i64::from(start) + 1;
        if n <= 524288 && n <= i64::from(count) * 2 {
            self.base = start;
            self.events.resize(n as usize, 0);
        }
    }

    pub(super) fn count_vehicle(&mut self, r: &VehicleRun, any_links: bool) {
        if any_links || r.block.is_some() {
            self.vehicles.insert(r.vehicle);
        } else {
            // Without through links, an inferred vehicle cannot leave its line.
            self.local += u32::from(r.order == 1);
        }
    }

    pub(super) fn unique(&self) -> u32 {
        self.local + self.vehicles.len() as u32
    }

    pub(super) fn include(&mut self, run: &VehicleRun, idle: u64, conflict: bool) {
        self.departures += 1;
        self.headways += u32::from(run.headway_only);
        self.estimated += u32::from(run.estimated);
        self.conflicts += u32::from(conflict);
        self.linked += u32::from(run.linked);
        self.idle += idle;
        let (start, end) = (run.departure_s, run.arrival_s);
        if start == end {
            self.instant += 1;
            return;
        }
        self.running += (i64::from(end) - i64::from(start)) as u64;
        if self.events.is_empty() {
            while self.ends.peek().is_some_and(|v| v.0 <= start) {
                self.ends.pop();
            }
            self.ends.push(Reverse(end));
            if self.ends.len() > self.peak as usize {
                self.peak = self.ends.len() as u32;
                self.peak_s = Some(start);
            }
        } else {
            self.events[(start - self.base) as usize] += 1;
            self.events[(end - self.base) as usize] -= 1;
        }
        if let Some(g) = self.grid {
            self.changes[g.before(start)] += 1;
            self.changes[g.before(end)] -= 1;
        }
    }

    pub(super) fn finish<'a>(
        mut self,
        feed: Option<&'a str>,
        route: Option<&'a str>,
        vehicles: u32,
    ) -> FleetSummary<'a> {
        let mut active = 0;
        for (k, change) in self.events.into_iter().enumerate() {
            active += change;
            if active > self.peak as i32 {
                self.peak = active as u32;
                self.peak_s = Some(self.base + k as i32);
            }
        }
        let mut running = 0;
        let in_service = self
            .changes
            .into_iter()
            .take(self.grid.map_or(0, ServiceGrid::len))
            .map(|change| {
                running += change;
                running as u32
            })
            .collect();
        FleetSummary {
            feed,
            route,
            trips: self.departures,
            vehicles,
            linked: self.linked,
            zero_duration: self.instant,
            headway_only: self.headways,
            estimated: self.estimated,
            peak: self.peak,
            peak_s: self.peak_s,
            conflicts: self.conflicts,
            running_s: self.running,
            idle_s: self.idle,
            grid: self.grid,
            in_service,
        }
    }
}
