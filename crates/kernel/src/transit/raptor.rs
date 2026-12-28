// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Range RAPTOR over a departure window, adapted from R5 7.6
//! `FastRaptorWorker` + `RaptorState` + `FrequencyRandomOffsets` (the router
//! used without fares): scheduled search carried from minute to minute,
//! frequency upper bounds, and Monte Carlo copies with random offsets drawn
//! in R5's order so results are reproducible with a seed.

mod grouped;
mod through;
use std::{collections::HashMap, sync::Arc};
use through::Trail;

use super::layer::{Pattern, TransitLayer};
use crate::jcompat::{objects_hash_int_double_double, MersenneTwister, TroveIntKeys};
use crate::CancelToken;

pub const UNREACHED: i32 = i32::MAX;
const DEPARTURE_STEP_SEC: i32 = 60;
const MINIMUM_BOARD_WAIT_SEC: i32 = 60;

/// A public transport mode, as the packages' `mode` names them. `AIR` is
/// not offered (nor part of `"TRANSIT"`). A route's mode follows from its
/// GTFS `route_type` (basic and extended types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TransitMode {
    /// `TRAM`: route types 0, 12 and 900-999.
    Tram,
    /// `SUBWAY`: route types 1 and 500-699.
    Subway,
    /// `RAIL`: route types 2, 100-199 and 300-499.
    Rail,
    /// `BUS`: route types 3, 11, 200-299 and 700-899.
    Bus,
    /// `FERRY`: route types 4, 1000-1099 and 1200-1299.
    Ferry,
    /// `CABLE_CAR`: route type 5.
    CableCar,
    /// `GONDOLA`: route types 6 and 1300-1399.
    Gondola,
    /// `FUNICULAR`: route types 7 and 1400-1499.
    Funicular,
}

impl TransitMode {
    /// Every mode: the packages' `"TRANSIT"`, the default of
    /// [`TransitParams::transit_modes`](crate::TransitParams::transit_modes).
    pub const ALL: &'static [TransitMode] = &[
        TransitMode::Tram,
        TransitMode::Subway,
        TransitMode::Rail,
        TransitMode::Bus,
        TransitMode::Ferry,
        TransitMode::CableCar,
        TransitMode::Gondola,
        TransitMode::Funicular,
    ];

    /// The name of the mode (`"BUS"`, `"CABLE_CAR"`, ...).
    pub fn name(self) -> &'static str {
        match self {
            TransitMode::Tram => "TRAM",
            TransitMode::Subway => "SUBWAY",
            TransitMode::Rail => "RAIL",
            TransitMode::Bus => "BUS",
            TransitMode::Ferry => "FERRY",
            TransitMode::CableCar => "CABLE_CAR",
            TransitMode::Gondola => "GONDOLA",
            TransitMode::Funicular => "FUNICULAR",
        }
    }

    /// The mode named `name` (upper case, as [`TransitMode::name`]
    /// gives it), or `None`.
    pub fn from_name(name: &str) -> Option<TransitMode> {
        TransitMode::ALL.iter().copied().find(|m| m.name() == name)
    }
}

/// What R5 makes of a GTFS route type (`TransitLayer.getTransitModes`):
/// `Some(Some(mode))`, `Some(None)` for AIR (1100-1199, which no mode
/// selects), `None` for a type R5 rejects.
pub(crate) fn route_type_mode(route_type: i32) -> Option<Option<TransitMode>> {
    use TransitMode::*;
    Some(Some(match route_type {
        100..=199 | 300..=499 => Rail,
        200..=299 | 700..=899 => Bus,
        500..=699 => Subway,
        900..=999 => Tram,
        1000..=1099 | 1200..=1299 => Ferry,
        1100..=1199 => return Some(None),
        1300..=1399 => Gondola,
        1400..=1499 => Funicular,
        0 | 12 => Tram,
        1 => Subway,
        2 => Rail,
        3 | 11 => Bus,
        4 => Ferry,
        5 => CableCar,
        6 => Gondola,
        7 => Funicular,
        _ => return None,
    }))
}

/// A small fixed-size bit set.
#[derive(Clone)]
struct BitSet(Vec<u64>);

impl BitSet {
    fn new(n: usize) -> Self {
        BitSet(vec![0; n.div_ceil(64)])
    }
    #[inline]
    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    #[inline]
    fn get(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 == 1
    }
    fn clear(&mut self) {
        self.0.iter_mut().for_each(|w| *w = 0);
    }
    fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(wi, &w)| {
            let mut w = w;
            std::iter::from_fn(move || {
                if w == 0 {
                    return None;
                }
                let b = w.trailing_zeros() as usize;
                w &= w - 1;
                Some(wi * 64 + b)
            })
        })
    }
}

/// One round's state (R5 `RaptorState`). The path bookkeeping arrays
/// (`previousPatterns`, `previousStop`, `previousBoardTime`,
/// `transferStop`) are only kept when `P` (paths requested): otherwise they
/// stay empty and every access to them is compiled out, so the plain matrix
/// runs the same code as before paths existed.
#[derive(Clone)]
struct State<const P: bool> {
    best: Vec<i32>,
    best_nt: Vec<i32>,
    updated: BitSet,
    nt_updated: BitSet,
    departure: i32,
    max_duration: i32,
    prev_pattern: Vec<i32>,
    prev_stop: Vec<i32>,
    prev_board: Vec<i32>,
    transfer_stop: Vec<i32>,
    /// Multiple trip IDs in one boarding round. Empty for time-only scans.
    through: HashMap<usize, Arc<Trail>>,
}

impl<const P: bool> State<P> {
    fn new(n: usize, max_duration: i32, departure: i32) -> Self {
        let m = if P { n } else { 0 };
        State {
            best: vec![UNREACHED; n],
            best_nt: vec![UNREACHED; n],
            updated: BitSet::new(n),
            nt_updated: BitSet::new(n),
            departure,
            max_duration,
            prev_pattern: vec![-1; m],
            prev_stop: vec![-1; m],
            prev_board: vec![-1; m],
            transfer_stop: vec![-1; m],
            through: HashMap::new(),
        }
    }

    /// `copy()`: values kept, update flags empty.
    fn copy(&self) -> Self {
        let n = self.best.len();
        State {
            best: self.best.clone(),
            best_nt: self.best_nt.clone(),
            updated: BitSet::new(n),
            nt_updated: BitSet::new(n),
            departure: self.departure,
            max_duration: self.max_duration,
            prev_pattern: self.prev_pattern.clone(),
            prev_stop: self.prev_stop.clone(),
            prev_board: self.prev_board.clone(),
            transfer_stop: self.transfer_stop.clone(),
            through: self.through.clone(),
        }
    }

    /// `copy()` into an existing state of the same size.
    fn copy_from(&mut self, o: &Self) {
        self.best.copy_from_slice(&o.best);
        self.best_nt.copy_from_slice(&o.best_nt);
        self.updated.clear();
        self.nt_updated.clear();
        self.departure = o.departure;
        self.max_duration = o.max_duration;
        if P {
            self.prev_pattern.copy_from_slice(&o.prev_pattern);
            self.prev_stop.copy_from_slice(&o.prev_stop);
            self.prev_board.copy_from_slice(&o.prev_board);
            self.transfer_stop.copy_from_slice(&o.transfer_stop);
            self.through.clone_from(&o.through);
        }
    }

    /// `setTimeAtStop(stop, time, fromPattern, fromStop, boardTime, transfer)`
    /// (`RaptorState.java:210-252`).
    #[inline]
    fn set_time_at_stop(
        &mut self,
        stop: usize,
        time: i32,
        pattern: i32,
        from_stop: i32,
        board_time: i32,
        transfer: bool,
    ) -> bool {
        if time >= self.departure + self.max_duration {
            return false;
        }
        let mut optimal = false;
        if !transfer && time < self.best_nt[stop] {
            self.best_nt[stop] = time;
            if P {
                self.through.remove(&stop);
                self.prev_pattern[stop] = pattern;
                self.prev_stop[stop] = from_stop;
                self.prev_board[stop] = board_time;
            }
            self.nt_updated.set(stop);
            optimal = true;
        }
        if time < self.best[stop] {
            self.best[stop] = time;
            if P {
                self.transfer_stop[stop] = if transfer { from_stop } else { -1 };
            }
            self.updated.set(stop);
            optimal = true;
        }
        optimal
    }

    fn set_departure_time(&mut self, departure: i32) {
        self.departure = departure;
        self.updated.clear();
        self.nt_updated.clear();
        let max_clock = departure + self.max_duration;
        if !P {
            // the same, written so that it vectorizes
            for t in self.best.iter_mut().chain(self.best_nt.iter_mut()) {
                *t = if *t >= max_clock { UNREACHED } else { *t };
            }
            return;
        }
        for i in 0..self.best.len() {
            if self.best[i] >= max_clock {
                self.best[i] = UNREACHED;
                if P {
                    self.transfer_stop[i] = -1;
                }
            }
            if self.best_nt[i] >= max_clock {
                self.best_nt[i] = UNREACHED;
                if P {
                    self.through.remove(&i);
                    self.prev_pattern[i] = -1;
                    self.prev_stop[i] = -1;
                    self.prev_board[i] = -1;
                }
            }
        }
    }

    /// Walking time within this round to the optimal arrival at `stop`
    /// (`RaptorState.transferTime`, `:337-340`).
    fn transfer_time(&self, stop: usize) -> i32 {
        match self.transfer_stop[stop] {
            -1 => 0,
            from => self.best[stop] - self.best_nt[from as usize],
        }
    }
}

/// `shorterAccessOrTransferLeg(here, there)` of round `r`
/// (`RaptorState.java:320-334`): round 0 compares access arrivals, later
/// rounds the transfer walks.
fn shorter_access_or_transfer_leg<const P: bool>(
    states: &[State<P>],
    r: usize,
    here: usize,
    there: usize,
) -> bool {
    if here == there {
        return false;
    }
    let s = &states[r];
    if r == 0 {
        s.best[here] < s.best[there]
    } else {
        s.transfer_time(here) < s.transfer_time(there)
    }
}

/// `minMergePrevious` of round `r` from round `r - 1`; ties prefer the
/// previous round (`RaptorState.java:180-198`).
fn min_merge_previous<const P: bool>(states: &mut [State<P>], r: usize) {
    let (prev, cur) = states.split_at_mut(r);
    let (p, c) = (&prev[r - 1], &mut cur[0]);
    if !P {
        // ties take the previous value, which is the same value: a min
        for (c, &p) in c.best.iter_mut().zip(&p.best) {
            *c = (*c).min(p);
        }
        for (c, &p) in c.best_nt.iter_mut().zip(&p.best_nt) {
            *c = (*c).min(p);
        }
        return;
    }
    for s in 0..c.best.len() {
        if p.best[s] <= c.best[s] {
            c.best[s] = p.best[s];
            if P {
                c.transfer_stop[s] = p.transfer_stop[s];
            }
        }
        if p.best_nt[s] <= c.best_nt[s] {
            c.best_nt[s] = p.best_nt[s];
            if P {
                if let Some(trail) = p.through.get(&s) {
                    c.through.insert(s, Arc::clone(trail));
                } else {
                    c.through.remove(&s);
                }
                c.prev_pattern[s] = p.prev_pattern[s];
                c.prev_stop[s] = p.prev_stop[s];
                c.prev_board[s] = p.prev_board[s];
            }
        }
    }
}

/// `stopWasUpdated` of round `r` (previous round `r - 1`, none for round 0).
#[inline]
fn stop_was_updated<const P: bool>(
    states: &[State<P>],
    r: usize,
    stop: usize,
    within_minute: bool,
) -> bool {
    if within_minute {
        states[r].updated.get(stop)
    } else {
        let prev = if r == 0 {
            UNREACHED
        } else {
            states[r - 1].best[stop]
        };
        states[r].best[stop] < prev
    }
}

/// First index in `0..n` where `pred` is false, for a `pred` that is true
/// on a prefix (`slice::partition_point` over indices).
#[inline]
fn partition_point_by(n: usize, pred: impl Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if pred(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// One pattern on a service date. A window only changes the range
/// into the flat selection buffer. Keep the dated source in trip order.
struct RunningTrips {
    scheduled: Vec<u32>,
    no_overtaking: bool,
    templates: Vec<Template>,
    selected: std::ops::Range<usize>,
}

struct Template {
    trip: u32,
    min_tt: i32,
    max_tt: i32,
    monotone: bool,
}

impl Template {
    fn new(index: usize, t: &super::layer::TripSchedule) -> Self {
        let d = &t.departures;
        let a = &t.arrivals;
        let monotone = a.len() == d.len()
            && (0..d.len()).all(|i| d[i] >= a[i])
            && (1..d.len()).all(|i| a[i] >= d[i - 1]);
        Self {
            trip: index as u32,
            min_tt: d.iter().copied().min().unwrap_or(0),
            max_tt: d.iter().copied().max().unwrap_or(0),
            monotone,
        }
    }
}

/// The running scheduled trips of a pattern copied into flat trip-major
/// tables, `arrivals[t * n_stops + i]` for the `t`-th running trip at the
/// pattern's `i`-th stop, so the scheduled round reads one array instead of
/// following a pointer per trip.
#[derive(Default)]
struct ScheduleTable {
    n_stops: usize,
    arrivals: Vec<i32>,
    departures: Vec<i32>,
}

/// Patterns running on the request date (R5 `FilteredPatterns`).
pub struct Filtered {
    draw_plan: std::sync::Arc<DrawPlan>,
    /// Per pattern, indices into `pattern.trips` of running scheduled and
    /// frequency trips, and whether scheduled trips never overtake.
    patterns: Vec<Option<RunningTrips>>,
    /// Per pattern, the running scheduled trips' times (empty if none).
    tables: Vec<ScheduleTable>,
    /// Local template indices, grouped by pattern. Refilled for each
    /// independent window without rebuilding scheduled arrival tables.
    selected: Vec<u32>,
    groups: Vec<Vec<grouped::Group>>,
    links: super::links::Runs,
    running_scheduled: Vec<bool>,
    running_frequency: Vec<bool>,
}

impl Filtered {
    /// Build tables only for patterns selected by TransitLayer::allowed_patterns.
    pub fn new(
        layer: &TransitLayer,
        active: &[bool],
        allowed: &[bool],
    ) -> Result<Filtered, String> {
        // FrequencyRandomOffsets.randomize draws an offset for every entry
        // of every frequency trip of the network with nextInt(headway),
        // which throws for a headway that is not positive: R5 then fails
        // every search that reaches a stop. peabiru fails the request.
        if let Some((trip, h)) = layer.non_positive_headway() {
            return Err(format!(
                "trip '{trip}' runs by frequency with a headway_secs of {h}; public \
                 transport cannot be routed on a network with such an entry: give it a \
                 positive headway_secs in frequencies.txt and build the network again"
            ));
        }
        let mut f = Filtered {
            draw_plan: std::sync::Arc::new(DrawPlan::new(layer)),
            patterns: Vec::with_capacity(layer.patterns.len()),
            tables: Vec::with_capacity(layer.patterns.len()),
            selected: Vec::new(),
            groups: Vec::new(),
            links: Default::default(),
            running_scheduled: vec![false; layer.patterns.len()],
            running_frequency: vec![false; layer.patterns.len()],
        };
        for (pi, p) in layer.patterns.iter().enumerate() {
            if !allowed[pi] {
                f.patterns.push(None);
                f.tables.push(ScheduleTable::default());
                continue;
            }
            let mut sched = Vec::new();
            let mut freq = Vec::new();
            for (ti, t) in p.trips.iter().enumerate() {
                if active[t.service as usize] {
                    if t.is_frequency() {
                        freq.push(Template::new(ti, t));
                    } else {
                        sched.push(ti as u32);
                    }
                }
            }
            let overtakes = sched.windows(2).any(|w| {
                let (a, b) = (&p.trips[w[0] as usize], &p.trips[w[1] as usize]);
                a.departures.iter().zip(&b.departures).any(|(x, y)| x > y)
            });
            let mut table = ScheduleTable {
                n_stops: p.stops.len(),
                arrivals: Vec::with_capacity(sched.len() * p.stops.len()),
                departures: Vec::with_capacity(sched.len() * p.stops.len()),
            };
            for &t in &sched {
                let trip = &p.trips[t as usize];
                // GTFS loading gives every trip one time per pattern stop
                if trip.arrivals.len() != p.stops.len() || trip.departures.len() != p.stops.len() {
                    return Err(format!(
                        "trip {} has {} times for {} stops",
                        trip.trip_id,
                        trip.arrivals.len(),
                        p.stops.len()
                    ));
                }
                table.arrivals.extend_from_slice(&trip.arrivals);
                table.departures.extend_from_slice(&trip.departures);
            }
            f.tables.push(table);
            let start = f.selected.len();
            f.selected.extend(0..freq.len() as u32);
            f.patterns.push(Some(RunningTrips {
                scheduled: sched,
                no_overtaking: !overtakes,
                templates: freq,
                selected: start..f.selected.len(),
            }));
            f.running_frequency[pi] = p.has_frequencies;
            f.running_scheduled[pi] = p.has_schedules;
        }
        f.links = super::links::Runs::new(layer, &f.running_scheduled, active);
        Ok(f)
    }
    /// Discard a template only if none of its periods can supply a vehicle
    /// on any round, minute or draw. Keep the RNG plan untouched. The extra
    /// headway in the upper bound covers Java truncation for a short period
    /// whose first random departure falls just after its end. Retain anomalous
    /// feeds on the ordinary path, where wrapping arithmetic is defined.
    pub(crate) fn restrict_window(
        &mut self,
        layer: &TransitLayer,
        start: i32,
        minutes: i32,
        max_secs: i32,
    ) {
        self.groups.resize_with(layer.patterns.len(), Vec::new);
        let earliest = i64::from(start) + i64::from(MINIMUM_BOARD_WAIT_SEC);
        let latest = i64::from(start) + i64::from(minutes - 1) * 60 + i64::from(max_secs);
        self.selected.clear();
        for (pi, pat) in self.patterns.iter_mut().enumerate() {
            let Some(running) = pat else { continue };
            let first_slot = self.selected.len();
            for (k, template) in running.templates.iter().enumerate() {
                let Template {
                    trip,
                    min_tt: lo,
                    max_tt: hi,
                    monotone,
                } = *template;
                let t = &layer.patterns[pi].trips[trip as usize];
                let keep = t.frequencies.iter().any(|e| {
                    const MAX: i32 = 1 << 28;
                    if e.start < 0
                        || e.start > e.end
                        || e.end >= MAX
                        || !(1..MAX).contains(&e.headway)
                        || lo <= -MAX
                        || hi >= MAX
                    {
                        return true;
                    }
                    let first = i64::from(e.start) + i64::from(lo);
                    let last = i64::from(e.end) + i64::from(e.headway) + i64::from(hi) + 1;
                    last >= earliest && (!monotone || first < latest)
                });
                if keep {
                    self.selected.push(k as u32);
                }
            }
            running.selected = first_slot..self.selected.len();
            self.running_frequency[pi] = !running.selected.is_empty();
            let trips = self.selected[running.selected.clone()]
                .iter()
                .map(|&id| running.templates[id as usize].trip);
            self.groups[pi] =
                grouped::group(&layer.patterns[pi], trips, &self.draw_plan.starts[pi]);
        }
    }
}

/// Stable draw order is part of the seeded matrix contract. Keep a slot for
/// every frequency, even if it is inactive on this date or outside the
/// departure window. Reordering or dropping one changes all subsequent draws.
struct DrawPlan {
    starts: Vec<Vec<usize>>,
    headways: Vec<i32>,
}

impl DrawPlan {
    fn new(layer: &TransitLayer) -> Self {
        let mut keys = TroveIntKeys::new();
        // Preserve the static Trove iteration order regardless of how many
        // neighbouring dates are active. Extra instances are appended below.
        let stop = layer
            .window_draws
            .first()
            .map_or(layer.patterns.len(), |d| d.pattern);
        for (pi, p) in layer.patterns[..stop].iter().enumerate() {
            if p.has_frequencies {
                keys.insert(pi as i32);
            }
        }
        let mut starts = vec![Vec::new(); layer.patterns.len()];
        let mut headways = Vec::new();
        for key in keys.iteration_order() {
            let pi = key as usize;
            starts[pi].reserve(layer.patterns[pi].trips.len());
            for trip in layer.patterns[pi].trips.iter() {
                starts[pi].push(headways.len());
                headways.extend(trip.frequencies.iter().map(|f| f.headway));
            }
        }
        let mut claimed = std::collections::HashSet::new();
        for source in &layer.window_draws {
            let pi = source.pattern;
            let trips = &layer.patterns[pi].trips;
            starts[pi].reserve(trips.len());
            for (trip, old) in trips.iter().zip(&source.inactive) {
                let first = match old {
                    Some(ti) if claimed.insert((source.original, *ti)) => {
                        starts[source.original][*ti]
                    }
                    _ => {
                        let next = headways.len();
                        headways.extend(trip.frequencies.iter().map(|f| f.headway));
                        next
                    }
                };
                starts[pi].push(first);
            }
        }
        Self { starts, headways }
    }
}

/// One flat random buffer per active worker, independent of trip count.
pub(crate) struct Offsets {
    plan: std::sync::Arc<DrawPlan>,
    offsets: Vec<i32>,
    mt: MersenneTwister,
}
impl Offsets {
    pub(crate) fn new(layer: &TransitLayer, mt: MersenneTwister) -> Self {
        Self::with_plan(std::sync::Arc::new(DrawPlan::new(layer)), mt)
    }
    fn with_plan(plan: std::sync::Arc<DrawPlan>, mt: MersenneTwister) -> Self {
        Self {
            offsets: Vec::with_capacity(plan.headways.len()),
            plan,
            mt,
        }
    }
    #[inline]
    pub(crate) fn get(&self, pattern: usize, trip: usize, entry: usize) -> i32 {
        self.offsets[self.plan.starts[pattern][trip] + entry]
    }
    pub(crate) fn randomize(&mut self) {
        self.offsets.clear();
        self.offsets
            .extend(self.plan.headways.iter().map(|&h| self.mt.next_int(h)));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FreqMode {
    MonteCarlo,
    UpperBound,
    /// peabiru's own, for [`route_expected_paths_into`]: a vehicle of a
    /// frequency entry is boarded at its expected time (half a headway
    /// after the traveller is ready, or after the start of the period), or
    /// with `exact_times` at its next scheduled departure, as
    /// `crate::options::search::frequency_board` gives them. The times are
    /// a function of the time the stop is reached that never decreases,
    /// so the search carries from minute to minute as the scheduled one.
    Expected,
}

/// What a RAPTOR search needs besides the network.
pub struct RaptorRequest {
    /// First departure, seconds after midnight of the service day.
    pub from_time: i32,
    /// Window length in minutes (one departure per minute).
    pub time_window: i32,
    pub max_rides: usize,
    /// `max_trip_duration` in seconds.
    pub max_duration: i32,
    /// `(int)(walkSpeed * 1000)`.
    pub walk_mms: i32,
    /// `max_walk_time` in minutes.
    pub max_walk_min: i32,
    /// `time_window * draws_per_minute`.
    pub monte_carlo_draws: i32,
    /// The seed; `None` draws from the clock as R5 does.
    pub seed: Option<i32>,
    /// Origin coordinates (they seed the per-origin generator).
    pub origin: (f64, f64),
}

impl RaptorRequest {
    /// Iterations per departure minute (R5 `getMonteCarloDrawsPerMinute`);
    /// an error for a window under one minute.
    pub fn iterations_per_minute(&self, has_frequencies: bool) -> Result<usize, String> {
        if self.time_window < 1 {
            return Err(format!(
                "time_window must be at least 1 minute, got {}",
                self.time_window
            ));
        }
        Ok(self.per_minute(has_frequencies))
    }

    /// [`Self::iterations_per_minute`] of a validated request.
    fn per_minute(&self, has_frequencies: bool) -> usize {
        if !has_frequencies || self.monte_carlo_draws <= 0 {
            1
        } else {
            (f64::from(self.monte_carlo_draws) / f64::from(self.time_window)).ceil() as usize
        }
    }

    /// Iterations of a validated request: minutes x iterations per minute.
    fn n_iterations(&self, has_frequencies: bool) -> usize {
        self.time_window.max(0) as usize * self.per_minute(has_frequencies)
    }
}

struct Worker<'a> {
    layer: &'a TransitLayer,
    transfers: &'a [Vec<(u32, i32)>],
    filtered: &'a Filtered,
    req: &'a RaptorRequest,
    n_stops: usize,
}

impl Worker<'_> {
    fn patterns_to_explore<const P: bool>(
        &self,
        input: &[State<P>],
        r: usize,
        running: &[bool],
        within_minute: bool,
    ) -> Vec<usize> {
        let mut set = BitSet::new(self.layer.patterns.len());
        let mut add = |stop: usize| {
            for &p in &self.layer.patterns_for_stop[stop] {
                if running[p as usize] {
                    set.set(p as usize);
                }
            }
        };
        if within_minute {
            // `stop_was_updated` is the update flag: visit just those stops
            input[r].updated.ones().for_each(&mut add);
        } else {
            for stop in 0..self.n_stops {
                if stop_was_updated(input, r, stop, within_minute) {
                    add(stop);
                }
            }
        }
        set.ones().collect()
    }

    fn scheduled_round<const P: bool>(&self, states: &mut [State<P>], r: usize) {
        let patterns =
            self.patterns_to_explore(states, r - 1, &self.filtered.running_scheduled, true);
        for pi in patterns {
            let Some(RunningTrips {
                scheduled: sched,
                no_overtaking,
                ..
            }) = &self.filtered.patterns[pi]
            else {
                continue;
            };
            self.through_round(states, r, pi);
            let table = &self.filtered.tables[pi];
            let ns = table.n_stops;
            let pattern: &Pattern = &self.layer.patterns[pi];
            let mut on_trip: Option<usize> = None; // index into `sched`
            let mut board_time = -1;
            let mut board_stop = -1;
            for (i, &stop) in pattern.stops.iter().enumerate() {
                let stop = stop as usize;
                if let Some(t) = on_trip {
                    if pattern.dropoffs[i] {
                        states[r].set_time_at_stop(
                            stop,
                            table.arrivals[t * ns + i],
                            pi as i32,
                            board_stop,
                            board_time,
                            false,
                        );
                    }
                }
                if stop_was_updated(states, r - 1, stop, true) && pattern.pickups[i] {
                    let earliest = states[r - 1].best[stop] + MINIMUM_BOARD_WAIT_SEC;
                    if let Some(t) = on_trip {
                        if earliest >= table.departures[t * ns + i] {
                            continue;
                        }
                    }
                    let dep = |t: usize| table.departures[t * ns + i];
                    let new_trip = match on_trip {
                        Some(cur) if *no_overtaking => {
                            let mut best = cur;
                            let mut cand = cur;
                            while cand > 0 {
                                cand -= 1;
                                if dep(cand) > earliest {
                                    best = cand;
                                } else {
                                    break;
                                }
                            }
                            Some(best)
                        }
                        _ if *no_overtaking => {
                            // Departures never decrease from one trip to the
                            // next, so R5's scan for the first trip leaving
                            // after `earliest` stops where this search lands.
                            let t = partition_point_by(sched.len(), |t| dep(t) <= earliest);
                            // (the scan also skips a departure of
                            // i32::MAX, and so every later one)
                            (t < sched.len() && dep(t) < i32::MAX).then_some(t)
                        }
                        _ => {
                            let mut best = None;
                            let mut best_dep = i32::MAX;
                            for t in 0..sched.len() {
                                let d = dep(t);
                                if d > earliest && d < best_dep {
                                    best = Some(t);
                                    best_dep = d;
                                }
                            }
                            best
                        }
                    };
                    // With paths, re-board the same trip here when that
                    // shortens the access/transfer walk: times are unchanged,
                    // only the walk/wait breakdown moves
                    // (`FastRaptorWorker.java:602-617`).
                    let reboard_for_paths = P
                        && on_trip.is_some()
                        && shorter_access_or_transfer_leg(states, r - 1, stop, board_stop as usize);
                    if (new_trip != on_trip || reboard_for_paths) && new_trip.is_some() {
                        on_trip = new_trip;
                        board_time = dep(new_trip.unwrap_or_default());
                        board_stop = stop as i32;
                    }
                }
            }
        }
    }

    fn frequency_round<const P: bool>(
        &self,
        states: &mut [State<P>],
        r: usize,
        mode: FreqMode,
        offsets: &Offsets,
    ) {
        let within_minute = mode != FreqMode::MonteCarlo;
        let patterns = self.patterns_to_explore(
            states,
            r - 1,
            &self.filtered.running_frequency,
            within_minute,
        );
        for pi in patterns {
            let Some(running) = &self.filtered.patterns[pi] else {
                continue;
            };
            let pattern = &self.layer.patterns[pi];
            if !P
                && mode != FreqMode::Expected
                && states[r].departure >= 0
                && states[r].departure < 1 << 27
                && states[r].max_duration < 1 << 27
            {
                if let Some(groups) = self.filtered.groups.get(pi).filter(|g| !g.is_empty()) {
                    for group in groups {
                        group.scan(pattern, states, r, mode, offsets);
                    }
                    continue;
                }
            }
            // Every stop's earliest boarding is at least a minute after the
            // departure (states hold clock times from the departure on),
            // and alighting at or after departure + max duration is
            // discarded. An entry whose vehicles all leave before the first
            // or, on a trip whose times never decrease, after the second
            // cannot change a state: skip it.
            let (dep, dur) = (
                i64::from(states[r].departure),
                i64::from(states[r].max_duration),
            );
            let earliest_any = dep + i64::from(MINIMUM_BOARD_WAIT_SEC);
            for &id in &self.filtered.selected[running.selected.clone()] {
                let Template {
                    trip: ti,
                    min_tt,
                    max_tt,
                    monotone,
                } = running.templates[id as usize];
                let trip = &pattern.trips[ti as usize];
                for (e, entry) in trip.frequencies.iter().enumerate() {
                    let (start, end, h) = (
                        i64::from(entry.start),
                        i64::from(entry.end),
                        i64::from(entry.headway),
                    );
                    // The bounds below are in i64 and the boarding rules
                    // in Java's wrapping int arithmetic: they agree while no
                    // value is near the int range (an unreadable time is
                    // INT_MISSING), and an entry with such a value is never
                    // skipped.
                    const TAME: i64 = 1 << 28;
                    let tame = [start, end, h, i64::from(min_tt), i64::from(max_tt)]
                        .iter()
                        .all(|v| v.abs() < TAME);
                    if tame {
                        let (last_board, first_board) = match mode {
                            FreqMode::MonteCarlo => {
                                let offset = i64::from(offsets.get(pi, ti as usize, e));
                                let n_trips = (end - (start + offset)) / h + 1;
                                if n_trips <= 0 {
                                    continue; // no vehicle of this entry boards
                                }
                                // (+1: the rule below still boards a vehicle
                                // that leaves one second before the earliest
                                // boarding time)
                                (
                                    start + offset + i64::from(max_tt) + (n_trips - 1) * h + 1,
                                    start + offset + i64::from(min_tt),
                                )
                            }
                            FreqMode::UpperBound => {
                                (end - h + i64::from(max_tt), start + h + i64::from(min_tt))
                            }
                            FreqMode::Expected => {
                                (end + i64::from(max_tt), start + i64::from(min_tt))
                            }
                        };
                        if last_board < earliest_any || (monotone && first_board >= dep + dur) {
                            continue;
                        }
                    }
                    let mut board_time: i32 = -1;
                    let mut board_pos = 0usize;
                    for (i, &stop) in pattern.stops.iter().enumerate() {
                        let stop = stop as usize;
                        if board_time > -1 && pattern.dropoffs[i] {
                            let alight = board_time.wrapping_add(
                                trip.arrivals[i].wrapping_sub(trip.departures[board_pos]),
                            );
                            states[r].set_time_at_stop(
                                stop,
                                alight,
                                pi as i32,
                                pattern.stops[board_pos] as i32,
                                board_time,
                                false,
                            );
                        }
                        if stop_was_updated(states, r - 1, stop, within_minute)
                            && pattern.pickups[i]
                        {
                            let earliest =
                                states[r - 1].best[stop].wrapping_add(MINIMUM_BOARD_WAIT_SEC);
                            let h = entry.headway;
                            let tt = trip.departures[i];
                            // getRandomFrequencyDepartureTime and
                            // getWorstCaseFrequencyDepartureTime, in Java int
                            // arithmetic (h > 0: see Filtered::new)
                            let cand = match mode {
                                FreqMode::MonteCarlo => {
                                    let offset = offsets.get(pi, ti as usize, e);
                                    let first = entry.start.wrapping_add(tt).wrapping_add(offset);
                                    let n_trips =
                                        (entry.end.wrapping_sub(entry.start.wrapping_add(offset)))
                                            / h
                                            + 1;
                                    let after = earliest.wrapping_sub(1);
                                    let k = if after <= first {
                                        0
                                    } else {
                                        after.wrapping_sub(first) / h + 1
                                    };
                                    if k < n_trips {
                                        first.wrapping_add(k.wrapping_mul(h))
                                    } else {
                                        -1
                                    }
                                }
                                FreqMode::UpperBound => {
                                    if entry.end.wrapping_sub(h).wrapping_add(tt) < earliest {
                                        -1
                                    } else {
                                        earliest
                                            .wrapping_add(h)
                                            .max(entry.start.wrapping_add(h).wrapping_add(tt))
                                    }
                                }
                                FreqMode::Expected => {
                                    crate::options::search::frequency_board(entry, tt, earliest)
                                        .unwrap_or(-1)
                                }
                            };
                            let stay = if board_time > -1 {
                                board_time.wrapping_add(
                                    trip.departures[i].wrapping_sub(trip.departures[board_pos]),
                                )
                            } else {
                                i32::MAX
                            };
                            if cand > -1 && cand < stay {
                                board_time = cand;
                                board_pos = i;
                            }
                        }
                    }
                }
            }
        }
    }

    fn transfers_round<const P: bool>(&self, state: &mut State<P>) {
        let max_mm = self.req.walk_mms.saturating_mul(self.req.max_walk_min * 60);
        let from: Vec<usize> = state.nt_updated.ones().collect();
        for stop in from {
            for &(target, mm) in &self.transfers[stop] {
                if mm < max_mm {
                    // saturating: past i32::MAX is past any max_duration
                    let t = state.best_nt[stop].saturating_add(mm / self.req.walk_mms);
                    state.set_time_at_stop(target as usize, t, -1, stop as i32, -1, true);
                }
            }
        }
    }
}

/// No path to a stop in an iteration.
pub const NO_PATH: u32 = u32::MAX;

/// One ride of a path and the transfer walk before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Leg {
    pub(crate) stay_seated: bool,
    /// Linked rides retain both the exact vehicle and positions for loops.
    pub(crate) linked: Option<(u32, u32, u32)>,
    pub(crate) pattern: u32,
    pub(crate) board_stop: u32,
    pub(crate) alight_stop: u32,
    /// Clock time at which the vehicle leaves the boarding stop.
    pub(crate) board_time: i32,
    pub(crate) ride_time: i32,
    /// Walking seconds of the transfer before this leg (0 for the first).
    pub(crate) transfer_time: i32,
}

/// The paths of one search, stored flat: what [`PathResults`] holds, with
/// every path's legs in one array and the per-iteration rows in another,
/// reused from origin to origin instead of a handful of small allocations
/// per path.
#[derive(Default)]
pub(crate) struct PathArena {
    legs: Vec<Leg>,
    /// Per path, its range in `legs`.
    paths: Vec<(u32, u32)>,
    /// Retained stops, increasing.
    retained: Vec<u32>,
    /// Column of each stop in the rows, `u32::MAX` if not retained.
    slot: Vec<u32>,
    /// Iteration-major rows of path indices (`NO_PATH` where none).
    path_of: Vec<u32>,
    n_rows: usize,
    /// The scheduled search's retained paths (R5 `retainedPaths`): per
    /// retained stop, the path built when its arrival last changed.
    kept: Vec<u32>,
    kept_arrival: Vec<i32>,
}

impl PathArena {
    fn reset(&mut self, n_stops: usize, retain: &[bool]) {
        self.legs.clear();
        self.paths.clear();
        self.retained.clear();
        self.retained.extend(
            (0..n_stops)
                .filter(|&s| retain.get(s).copied().unwrap_or(false))
                .map(|s| s as u32),
        );
        self.slot.clear();
        self.slot.resize(n_stops, u32::MAX);
        for (k, &s) in self.retained.iter().enumerate() {
            self.slot[s as usize] = k as u32;
        }
        self.path_of.clear();
        self.n_rows = 0;
        self.kept.clear();
        self.kept.resize(self.retained.len(), NO_PATH);
        self.kept_arrival.clear();
        self.kept_arrival.resize(self.retained.len(), -1);
    }

    /// Number of distinct paths.
    pub(crate) fn len(&self) -> usize {
        self.paths.len()
    }

    /// The legs of path `k`.
    pub(crate) fn legs(&self, k: u32) -> &[Leg] {
        let (a, b) = self.paths[k as usize];
        &self.legs[a as usize..b as usize]
    }

    /// Index of the path to `stop` in `iteration`, if any.
    pub(crate) fn index(&self, iteration: usize, stop: usize) -> Option<u32> {
        let k = *self.slot.get(stop)?;
        if k == u32::MAX || iteration >= self.n_rows {
            return None;
        }
        match self.path_of[iteration * self.retained.len() + k as usize] {
            NO_PATH => None,
            i => Some(i),
        }
    }

    /// `new Path(state, stop)` (`Path.java:30-95`): step back through the
    /// rounds, skipping rounds that did not change the stop's vehicle
    /// arrival, recording each ride and the transfer that led to it.
    /// Returns the new path's index.
    fn reconstruct<const P: bool>(&mut self, states: &[State<P>], stop: usize) -> u32 {
        let start = self.legs.len();
        let mut r = states.len() - 1;
        let mut stop = stop;
        while r > 0 {
            let (prev, cur) = (&states[r - 1], &states[r]);
            if prev.best_nt[stop] == cur.best_nt[stop] {
                r -= 1;
                continue;
            }
            let trail = cur.through.get(&stop);
            let alight = cur.best_nt[stop];
            let board = cur.prev_board[stop];
            let pattern = cur.prev_pattern[stop] as u32;
            let alight_stop = stop as u32;
            stop = cur.prev_stop[stop] as usize;
            let board_stop = stop as u32;
            r -= 1;
            let prev = &states[r];
            let transfer_time = match prev.transfer_stop[stop] {
                -1 => 0,
                from => {
                    let t = prev.best[stop] - prev.best_nt[from as usize];
                    stop = from as usize;
                    t
                }
            };
            if let Some(t) = trail {
                t.append_reversed(&mut self.legs, transfer_time);
                continue;
            }
            self.legs.push(Leg {
                stay_seated: false,
                linked: None,
                pattern,
                board_stop,
                alight_stop,
                board_time: board,
                ride_time: alight - board,
                transfer_time,
            });
        }
        self.legs[start..].reverse();
        self.paths.push((start as u32, self.legs.len() as u32));
        (self.paths.len() - 1) as u32
    }

    /// `pathToEachStop` (`FastRaptorWorker.java:472-494`): one row of path
    /// indices. With `reuse` (the scheduled search only) an unchanged
    /// arrival at a stop keeps the path built at a later minute, as R5's
    /// `retainedPaths`.
    fn add_row<const P: bool>(&mut self, states: &[State<P>], reuse: bool) {
        let last = &states[states.len() - 1];
        let n = self.retained.len();
        self.path_of.resize(self.path_of.len() + n, NO_PATH);
        let row0 = self.n_rows * n;
        self.n_rows += 1;
        for k in 0..n {
            let s = self.retained[k] as usize;
            let arrival = last.best_nt[s];
            if arrival == UNREACHED {
                continue;
            }
            if reuse && self.kept_arrival[k] == arrival {
                self.path_of[row0 + k] = self.kept[k];
                continue;
            }
            let i = self.reconstruct(states, s);
            self.path_of[row0 + k] = i;
            if reuse {
                self.kept[k] = i;
                self.kept_arrival[k] = arrival;
            }
        }
    }
}

/// Vehicle-arrival durations of every iteration at every stop, stop-major:
/// `get(stop)[k]` is iteration `k`'s value (`UNREACHED` where none), so
/// propagation to a destination reads each stop's iterations contiguously.
#[derive(Default)]
pub(crate) struct StopTimes {
    n_iter: usize,
    data: Vec<i32>,
    /// Per stop, the least value over the iterations.
    min: Vec<i32>,
}

impl StopTimes {
    pub(crate) fn n_iterations(&self) -> usize {
        self.n_iter
    }

    #[inline]
    pub(crate) fn get(&self, stop: usize) -> &[i32] {
        &self.data[stop * self.n_iter..(stop + 1) * self.n_iter]
    }

    /// The least value of `stop` over all iterations.
    #[inline]
    pub(crate) fn min(&self, stop: usize) -> i32 {
        self.min[stop]
    }

    /// Empty the buffer for `n_iter` iterations of `n_stops` stops, all
    /// `UNREACHED`.
    pub(crate) fn reset(&mut self, n_stops: usize, n_iter: usize) {
        self.n_iter = n_iter;
        self.data.clear();
        self.data.resize(n_iter * n_stops, UNREACHED);
        self.min.clear();
        self.min.resize(n_stops, UNREACHED);
    }

    /// Set iteration `k` from its per-stop values.
    pub(crate) fn set_iteration(&mut self, k: usize, values: &[i32]) {
        for (s, &t) in values.iter().enumerate() {
            self.data[s * self.n_iter + k] = t;
            if t < self.min[s] {
                self.min[s] = t;
            }
        }
    }
}

/// [`route`] writing into a reused stop-major buffer; incomplete when
/// `cancel` is cancelled meanwhile.
pub(crate) fn route_stop_major(
    layer: &TransitLayer,
    transfers: &[Vec<(u32, i32)>],
    filtered: &Filtered,
    access: &[(u32, i32)],
    req: &RaptorRequest,
    cancel: &CancelToken,
    out: &mut StopTimes,
) {
    let n_stops = layer.stop_ids.len();
    let n_iter = req.n_iterations(layer.has_frequencies);
    out.n_iter = n_iter;
    out.data.clear();
    out.data.resize(n_iter * n_stops, UNREACHED);
    out.min.clear();
    out.min.resize(n_stops, UNREACHED);
    let mut k = 0;
    let mut arena = PathArena::default();
    route_impl::<false>(
        layer,
        transfers,
        filtered,
        access,
        req,
        cancel,
        &mut arena,
        false,
        |_, arr| {
            for (s, &t) in arr.iter().enumerate() {
                out.data[s * n_iter + k] = t;
                if t < out.min[s] {
                    out.min[s] = t;
                }
            }
            k += 1;
        },
    );
    debug_assert!(k == n_iter || cancel.is_cancelled());
}

/// [`route_with_paths`] into reused buffers: `times` gets the durations
/// iteration-major (`times[i * n_stops + stop]`), `arena` the paths;
/// incomplete when `cancel` is cancelled meanwhile.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_paths_into(
    layer: &TransitLayer,
    transfers: &[Vec<(u32, i32)>],
    filtered: &Filtered,
    access: &[(u32, i32)],
    req: &RaptorRequest,
    retain: &[bool],
    cancel: &CancelToken,
    times: &mut Vec<i32>,
    arena: &mut PathArena,
) {
    times.clear();
    arena.reset(layer.stop_ids.len(), retain);
    route_impl::<true>(
        layer,
        transfers,
        filtered,
        access,
        req,
        cancel,
        arena,
        false,
        |_, arr| times.extend_from_slice(arr),
    );
}

/// [`route_paths_into`] without random draws, one iteration per departure
/// minute whatever the network: a vehicle of a frequency-based trip is
/// boarded at its expected time (60 s after the stop is reached, then half
/// a headway; with `exact_times`, at its next scheduled departure), as the
/// search of `trip_options()` boards it. `req.monte_carlo_draws` and
/// `req.seed` are not read. peabiru's own: R5 has no such search with
/// paths.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_expected_paths_into(
    layer: &TransitLayer,
    transfers: &[Vec<(u32, i32)>],
    filtered: &Filtered,
    access: &[(u32, i32)],
    req: &RaptorRequest,
    retain: &[bool],
    cancel: &CancelToken,
    times: &mut Vec<i32>,
    arena: &mut PathArena,
) {
    times.clear();
    arena.reset(layer.stop_ids.len(), retain);
    route_impl::<true>(
        layer,
        transfers,
        filtered,
        access,
        req,
        cancel,
        arena,
        true,
        |_, arr| times.extend_from_slice(arr),
    );
}

/// The search, handing each iteration's durations at every stop to
/// `sink(departure, durations)` in R5 iteration order. It stops early,
/// leaving the iterations after it out, when `cancel` is cancelled: checked
/// at every departure minute and every Monte Carlo draw.
#[allow(clippy::too_many_arguments)]
fn route_impl<const P: bool>(
    layer: &TransitLayer,
    transfers: &[Vec<(u32, i32)>],
    filtered: &Filtered,
    access: &[(u32, i32)],
    req: &RaptorRequest,
    cancel: &CancelToken,
    arena: &mut PathArena,
    expected: bool,
    mut sink: impl FnMut(i32, &[i32]),
) {
    let n_stops = layer.stop_ids.len();
    let w = Worker {
        layer,
        transfers,
        filtered,
        req,
        n_stops,
    };
    // without frequency-based trips the two searches are the same one
    let expected = expected && layer.has_frequencies;
    let per_minute = req.per_minute(layer.has_frequencies);
    let mt = match req.seed {
        Some(seed) => {
            let h = objects_hash_int_double_double(seed, req.origin.0, req.origin.1);
            MersenneTwister::from_long(i64::from(h))
        }
        None => MersenneTwister::from_long(crate::sys::clock_seed()),
    };
    let mut offsets = Offsets::with_plan(filtered.draw_plan.clone(), mt);
    let mut sched: Vec<State<P>> = Vec::new();
    // Monte Carlo copies of `sched`, reused from draw to draw.
    let mut draw: Vec<State<P>> = Vec::new();
    let mut durations = vec![UNREACHED; n_stops];
    let mut emit = |arr: &[i32], dep: i32, sink: &mut dyn FnMut(i32, &[i32])| {
        for (d, &t) in durations.iter_mut().zip(arr) {
            *d = if t == UNREACHED { UNREACHED } else { t - dep };
        }
        sink(dep, &durations);
    };
    let to_time = req.from_time + req.time_window * DEPARTURE_STEP_SEC;
    let mut dep = to_time - DEPARTURE_STEP_SEC;
    while dep >= req.from_time {
        if cancel.is_cancelled() {
            return;
        }
        if sched.is_empty() {
            sched = (0..=req.max_rides)
                .map(|_| State::new(n_stops, req.max_duration, dep))
                .collect();
        } else {
            for s in &mut sched {
                s.set_departure_time(dep);
            }
        }
        for &(stop, t) in access {
            sched[0].set_time_at_stop(stop as usize, t.saturating_add(dep), -1, -1, -1, true);
        }
        if layer.has_schedules || expected {
            for r in 1..=req.max_rides {
                min_merge_previous(&mut sched, r);
                w.scheduled_round(&mut sched, r);
                if layer.has_frequencies {
                    let mode = if expected {
                        FreqMode::Expected
                    } else {
                        FreqMode::UpperBound
                    };
                    w.frequency_round(&mut sched, r, mode, &offsets);
                }
                if r < req.max_rides {
                    w.transfers_round(&mut sched[r]);
                }
            }
        }
        if layer.has_frequencies && !expected {
            for _ in 0..per_minute {
                if cancel.is_cancelled() {
                    return;
                }
                if draw.is_empty() {
                    draw = sched.iter().map(State::copy).collect();
                } else {
                    for (f, s) in draw.iter_mut().zip(&sched) {
                        f.copy_from(s);
                    }
                }
                let f = &mut draw;
                offsets.randomize();
                for r in 1..=req.max_rides {
                    min_merge_previous(f, r);
                    w.scheduled_round(f, r);
                    w.frequency_round(f, r, FreqMode::MonteCarlo, &offsets);
                    if r < req.max_rides {
                        w.transfers_round(&mut f[r]);
                    }
                }
                if P {
                    // No reuse across Monte Carlo draws (`:423-425`).
                    arena.add_row(f, false);
                }
                emit(&f[req.max_rides].best_nt, dep, &mut sink);
            }
        } else {
            if P {
                // a path with expected boarding times is rebuilt at every
                // minute: one kept from a later minute would wait longer
                // for its first vehicle than the expected wait
                arena.add_row(&sched, !expected);
            }
            emit(&sched[req.max_rides].best_nt, dep, &mut sink);
        }
        dep -= DEPARTURE_STEP_SEC;
    }
}
