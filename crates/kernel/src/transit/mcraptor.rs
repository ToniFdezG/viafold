// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Sampled fare matrices. Each draw searches from all access stops
//! and reports the earliest eligible arrival at every alighting stop.
//! Departure clocks and frequency offsets use independent generators.
//!
//! The lists follow R5's fare dominance and iteration rules. Only
//! calculator progress survives an accepted state. A matrix never
//! reconstructs the chain of vehicle and street legs.
//!
//! - the dominating lists hold, beside each state, the values the
//!   comparisons read ([`Entry`]), and a removal compacts the list in place;
//! - a state's fare comes from the fare variables of the state behind it
//!   ([`FareCalculator::ride`]) instead of from all its rides, and is
//!   worked out once per boarding rather than once per stop alighted at;
//! - a state that no list accepts is not kept (R5 leaves it to the garbage
//!   collector);
//! - `bestStatesBeforeRound` keeps only the states a round can board with.
//!
//! One decision differs on purpose: on a pattern of frequency-based trips
//! a state boards every trip at its earliest departure over all the
//! trip's frequency entries ([`McRaptor::ride_frequencies`]), where R5
//! keeps only the last entry of the last trip and so does not ride those
//! trips before their last period of the day.

mod through;
use super::events::{EventTimes, Order};
use super::layer::TransitLayer;
use super::raptor::{DrawPlan, Offsets, UNREACHED};
use crate::fares::{FareBounds, FareCalculator, FareProgress};
use crate::jcompat::{double_hash, objects_hash, MersenneTwister};
use crate::CancelToken;

/// `McRaptorSuboptimalPathProfileRouter.BOARD_SLACK`.
const BOARD_SLACK: i32 = 60;

/// What a search needs besides the network (R5's `ProfileRequest`).
pub(crate) struct McRequest {
    pub(crate) from_time: i32,
    pub(crate) to_time: i32,
    /// `maxTripDurationMinutes * 60`.
    pub(crate) max_trip_s: i32,
    pub(crate) max_rides: usize,
    /// Maximum fare in cents.
    pub(crate) max_fare: i32,
    pub(crate) monte_carlo_draws: i32,
    /// `(double) (request.walkSpeed * 1000)`, mm/s.
    pub(crate) walk_mms: f64,
    /// The seed of the frequency offsets (`None`: from the clock).
    pub(crate) seed: Option<i32>,
    /// Coordinates used to seed departure sampling and offsets.
    pub(crate) origin: (f64, f64),
}

/// A state bag (`McRaptorStateBag`): the best states, and those whose last
/// step was not a walk between stops.
#[derive(Default, Clone)]
struct Bag {
    best: Vec<Entry>,
    nt: Vec<Entry>,
}

/// Comparisons use the fare at this stop. Consumed fare excludes
/// transferable credit that may still reduce the final cost.
#[derive(Debug, Clone, Copy)]
struct Entry {
    id: u32,
    time: i32,
    round: i32,
    paid: i32,
    consumed: i32,
    value: i32,
    expiration: i32,
    number: i32,
}

/// The fare of the states that alight from one boarding, once worked out:
/// what the calculator returns and its variables.
type Memo = Option<(FareBounds, FareProgress)>;

/// The pattern scratch of a state on board a scheduled trip
/// (`tripIndicesInPattern`, `boardStopPositionInPattern`), and the fare of
/// the states that alight from that boarding.
#[derive(Debug, Clone, Copy)]
struct Slot {
    trip: i32,
    board_pos: i32,
    prior_time: i32,
    /// Cleared on every boarding.
    memo: Memo,
}

/// A state on board along a pattern with a [`Timetable`]: what the scratch
/// maps hold for it, beside it.
#[derive(Debug, Clone, Copy)]
struct Rider {
    /// The state, and its time.
    s: u32,
    s_time: i32,
    /// Trip among the running trips and its boarding time.
    k: u32,
    board_time: i32,
    /// It boarded at the pattern's last visit to its stop.
    at_last_visit: bool,
    /// A state that boarded the same trip before it, at the last visit to
    /// its own stop, offers states no worse than this one's at every stop
    /// (see [`McRaptor::ride_timetable`]).
    shadowed: bool,
    memo: Memo,
}

/// A state on board a frequency-based trip (see
/// [`McRaptor::ride_frequencies`]): the trip, where and when it boarded.
#[derive(Debug, Clone, Copy)]
struct FreqRider {
    s: u32,
    s_time: i32,
    trip: u32,
    board_pos: u32,
    board_time: i32,
    memo: Memo,
}

/// Only accepted entries keep a fare history. Walking and continuing
/// in the same vehicle retain the charge at the preceding boarding.
enum FareFrom<'a> {
    Access,
    Walk(Entry),
    Ride {
        prior: (u32, i32),
        pattern: i32,
        board_time: i32,
        memo: &'a mut Memo,
    },
    Through {
        at: i32,
        fare: (FareBounds, FareProgress),
    },
}

impl FareFrom<'_> {
    fn previous_time(&self) -> Option<i32> {
        match self {
            Self::Access => None,
            Self::Walk(e) => Some(e.time),
            Self::Ride { prior, .. } => Some(prior.1),
            Self::Through { at, .. } => Some(*at),
        }
    }

    fn off_vehicle(&self) -> bool {
        matches!(self, Self::Ride { .. } | Self::Through { .. })
    }
}

impl Entry {
    /// The fare of the entry's state (with the fare list).
    fn fare(&self) -> FareBounds {
        FareBounds {
            paid: self.paid,
            value: self.value,
            number: self.number,
            expiration: self.expiration,
        }
    }
}

/// Scan in list order. Refuse the new entry without changing the suffix at
/// the first state of the list that dominates it; the states before that
/// one which `new` dominates are removed; `new` goes to the end when no
/// state refuses it.
///
/// R5 (and the first version of this port) removes each state at once,
/// shifting the rest of the list down, then goes on from the same index.
/// Here the states that stay are moved down as the scan goes (`w` is where
/// the next one goes, `r` the next to examine), and a refusal moves the
/// states not yet examined down as well. Both examine every state once, in
/// the list's order, with the same two tests on the same values, and leave
/// the survivors in their order followed by the unexamined ones: the same
/// list, and the same answer.
#[inline(always)]
fn list_add(list: &mut Vec<Entry>, new: Entry) -> bool {
    let n = list.len();
    let mut w = 0;
    for r in 0..n {
        let old = list[r];
        if fare_better_or_equal(&old, &new) {
            if w != r {
                list.copy_within(r..n, w);
                list.truncate(n - (r - w));
            }
            return false;
        }
        if !fare_better_or_equal(&new, &old) {
            if w != r {
                list[w] = old;
            }
            w += 1;
        }
    }
    list.truncate(w);
    list.push(new);
    true
}

/// [`fare_better_or_equal`] of two states of the same time, from their
/// fares.
#[inline(always)]
fn fare_no_worse(a: &FareBounds, b: &FareBounds) -> bool {
    a.paid <= b.paid.wrapping_sub(b.value)
        || (a.paid <= b.paid
            && a.value >= b.value
            && a.expiration >= b.expiration
            && a.number >= b.number)
}

/// `FareDominatingList.betterOrEqual(a, b)`.
#[inline(always)]
fn fare_better_or_equal(a: &Entry, b: &Entry) -> bool {
    a.time <= b.time
        && (a.paid <= b.consumed
            || (a.paid <= b.paid
                && a.value >= b.value
                && a.expiration >= b.expiration
                && a.number >= b.number))
}

/// A bit set over stops or patterns.
#[derive(Clone)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Bits(vec![0; n.div_ceil(64)])
    }
    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn clear(&mut self) {
        self.0.iter_mut().for_each(|w| *w = 0);
    }
    fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }
    fn or(&mut self, o: &Bits) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a |= b;
        }
    }
    fn ones(&self) -> Vec<usize> {
        let mut v = Vec::new();
        for (wi, &w) in self.0.iter().enumerate() {
            let mut w = w;
            while w != 0 {
                v.push(wi * 64 + w.trailing_zeros() as usize);
                w &= w - 1;
            }
        }
        v
    }
}

/// The router. Build it once per origin (it holds the per-draw state).
pub(crate) struct McRaptor<'a> {
    layer: &'a TransitLayer,
    transfers: &'a crate::transit::speed::Transfers,
    /// Per pattern: running on the date and of an allowed mode.
    allowed: &'a [bool],
    /// Per service: running on the date.
    active: &'a [bool],
    schedules: &'a Schedules,
    req: &'a McRequest,
    calc: &'a FareCalculator,
    offsets: Offsets,
    // per draw
    /// Per accepted entry, indexed by its ID for the current draw.
    progress: Vec<FareProgress>,
    /// A bag per stop; `has_bag` tells the stops whose bag the draw has
    /// made (`with_bag`, in the order they were made). The lists of the
    /// other stops are empty: a draw empties those it made instead of
    /// freeing them, so the next draw does not allocate them again.
    bags: Vec<Bag>,
    has_bag: Vec<bool>,
    with_bag: Vec<u32>,
    /// `bestStatesBeforeRound`, of every stop one after the other: the
    /// `(state, time)` of the best states of the round before the current
    /// one, in list order; `before_range` has each stop's part (empty for
    /// a stop without a bag at the start of the round).
    before: Vec<(u32, i32)>,
    before_range: Vec<(u32, u32)>,
    /// `do_transfers`' stops reached by a transfer.
    by_transfer: Bits,
    /// The states on board along a pattern.
    on_board: Vec<u32>,
    /// The same along a pattern with a timetable.
    riders: Vec<Rider>,
    /// The same along a pattern of frequency-based trips.
    freq_riders: Vec<FreqRider>,
    /// With the fare list, [`FareCalculator::exact_within`] the rides of
    /// a search: `ride_timetable` may then leave shadowed states behind.
    exact_fares: bool,
    /// Per running trip of the pattern being ridden: the fares offered by
    /// the states on board that can shadow others (none of them no worse
    /// than another); `shadow_trips` lists the trips with any.
    shadow: Vec<Vec<FareBounds>>,
    shadow_trips: Vec<u32>,
    touched_stops: Bits,
    touched_patterns: Bits,
    round: i32,
    departure: i32,
    /// Per pattern scratch: the latest (trip, board position) of a
    /// scheduled trip put for a state, by fare progress index.
    slot: Vec<Slot>,
}

/// The times of a pattern's trips, laid out for the search.
struct Timetable {
    /// `departures[pos * settled.len() + k]` is the departure of the kth running trip.
    times: EventTimes,
    /// Per running trip: the first position from which its arrivals never
    /// decrease to the end of the pattern (0 for a trip whose times are in
    /// order).
    settled: Vec<u32>,
    /// Per position: the pattern does not come back to this stop later.
    last_visit: Vec<bool>,
    /// Per position: the pattern has been at this stop before.
    revisit: Vec<bool>,
}

/// The timetables of the patterns a search may ride that run by schedule
/// only: the same numbers as `pattern.trips[..].departures` and
/// `.arrivals`, copied stop by stop so that the trips at one stop are side
/// by side (R5, and the search without a timetable, follow a pointer per
/// trip). Made once per request and shared by its searches.
pub(crate) struct Schedules {
    /// Every worker draws its own offsets in this shared order.
    draw_plan: std::sync::Arc<DrawPlan>,
    tables: Vec<Option<Timetable>>,
    links: super::links::Runs,
}

impl Schedules {
    /// `allowed` and `active` as [`McRaptor::new`] takes them.
    pub(crate) fn new(layer: &TransitLayer, allowed: &[bool], active: &[bool]) -> Self {
        Schedules {
            draw_plan: std::sync::Arc::new(DrawPlan::new(layer)),
            links: super::links::Runs::new(layer, allowed, active),
            tables: layer
                .patterns
                .iter()
                .enumerate()
                .map(|(pi, p)| {
                    let n = p.stops.len();
                    // only where the search reads a time of every trip at
                    // every stop: a pattern it may ride, by schedule alone
                    // (so that no trip is a frequency trip), each trip with
                    // a time per stop
                    if !allowed[pi]
                        || !p.has_schedules
                        || p.has_frequencies
                        || p.trips.iter().any(|t| {
                            t.is_frequency() || t.departures().len() != n || t.arrivals().len() != n
                        })
                    {
                        return None;
                    }
                    let trips: Vec<u32> = (0..p.trips.len() as u32)
                        .filter(|&t| active[p.trips[t as usize].service as usize])
                        .collect();
                    let times = EventTimes::table(p, &trips, Order::Stop);
                    let settled = trips
                        .iter()
                        .map(|&t| {
                            let a = p.trips[t as usize].arrivals();
                            let mut from = n.saturating_sub(1);
                            while from > 0 && a[from - 1] <= a[from] {
                                from -= 1;
                            }
                            from as u32
                        })
                        .collect();
                    let last_visit = (0..n)
                        .map(|pos| !p.stops[pos + 1..].contains(&p.stops[pos]))
                        .collect();
                    let revisit = (0..n)
                        .map(|pos| p.stops[..pos].contains(&p.stops[pos]))
                        .collect();
                    Some(Timetable {
                        times,
                        settled,
                        last_visit,
                        revisit,
                    })
                })
                .collect(),
        }
    }
}

impl<'a> McRaptor<'a> {
    pub(crate) fn new(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        allowed: &'a [bool],
        active: &'a [bool],
        schedules: &'a Schedules,
        req: &'a McRequest,
        calc: &'a FareCalculator,
    ) -> Self {
        let n_stops = layer.stop_ids.len();
        let offsets_mt = match req.seed {
            Some(seed) => MersenneTwister::from_long(i64::from(objects_hash(&[
                seed,
                double_hash(req.origin.0),
                double_hash(req.origin.1),
            ]))),
            None => MersenneTwister::from_long(crate::sys::clock_seed()),
        };
        let exact_fares = calc.exact_within(req.max_rides);
        McRaptor {
            layer,
            transfers,
            allowed,
            active,
            schedules,
            req,
            calc,
            offsets: Offsets::with_plan(schedules.draw_plan.clone(), offsets_mt),
            progress: Vec::new(),
            bags: vec![Bag::default(); n_stops],
            has_bag: vec![false; n_stops],
            with_bag: Vec::new(),
            before: Vec::new(),
            before_range: vec![(0, 0); n_stops],
            by_transfer: Bits::new(n_stops),
            on_board: Vec::new(),
            riders: Vec::new(),
            freq_riders: Vec::new(),
            exact_fares,
            shadow: Vec::new(),
            shadow_trips: Vec::new(),
            touched_stops: Bits::new(n_stops),
            touched_patterns: Bits::new(layer.patterns.len()),
            round: 0,
            departure: 0,
            slot: Vec::new(),
        }
    }

    /// Send stop durations for each draw, in sampling order.
    pub(crate) fn route(
        &mut self,
        access: &[(u32, i32)],
        cancel: &CancelToken,
        mut sink: impl FnMut(usize, &[i32]),
    ) -> Result<(), crate::RouteError> {
        let r = self.req;
        let deps = super::sampling::departures(
            r.origin,
            r.seed,
            r.from_time..r.to_time,
            r.monte_carlo_draws,
            cancel,
        )?;
        let n_stops = self.layer.stop_ids.len();
        let mut times = vec![UNREACHED; n_stops];
        for (index, dep) in deps.into_iter().enumerate() {
            cancel.check()?;
            self.departure = dep;
            self.offsets.randomize();
            for &s in &self.with_bag {
                let bag = &mut self.bags[s as usize];
                bag.best.clear();
                bag.nt.clear();
                self.has_bag[s as usize] = false;
                self.before_range[s as usize] = (0, 0);
            }
            self.with_bag.clear();
            self.progress.clear();
            self.touched_patterns.clear();
            self.touched_stops.clear();
            self.round = 0;
            for &(stop, t) in access {
                if self
                    .add_state(stop, dep.wrapping_add(t), FareFrom::Access)
                    .map_err(crate::RouteError::Invalid)?
                {
                    self.touched_stops.set(stop as usize);
                }
            }
            self.mark_patterns();
            self.round += 1;
            while self.do_one_round().map_err(crate::RouteError::Invalid)?
                && self.round < self.req.max_rides as i32 + 1
            {
                cancel.check()?;
            }
            cancel.check()?;
            self.collate(&mut times);
            sink(index, &times);
        }
        Ok(())
    }

    fn mark_patterns(&mut self) {
        self.touched_patterns.clear();
        for stop in self.touched_stops.ones() {
            for &p in &self.layer.patterns_for_stop[stop] {
                self.touched_patterns.set(p as usize);
            }
        }
        self.touched_stops.clear();
    }

    /// A boarding has one fare across all its alighting stops.
    /// Walks and through services keep their existing transfer rights.
    #[inline]
    fn charge(&self, from: FareFrom<'_>) -> (FareBounds, FareProgress) {
        match from {
            FareFrom::Access => {
                let progress = FareProgress::default();
                (self.calc.bounds(&progress), progress)
            }
            FareFrom::Walk(e) => (e.fare(), self.progress[e.id as usize]),
            FareFrom::Through { fare, .. } => fare,
            FareFrom::Ride {
                prior,
                pattern,
                board_time,
                memo,
            } => *memo.get_or_insert_with(|| {
                let progress =
                    self.calc
                        .ride(&self.progress[prior.0 as usize], pattern, board_time);
                (self.calc.bounds(&progress), progress)
            }),
        }
    }

    /// Keep a single copy of the calculator state for both lists. A
    /// rejected arrival consumes no slot. The two insertions must run
    /// independently because transfer walks can dominate only in `best`.
    fn add_state(&mut self, stop: u32, time: i32, from: FareFrom<'_>) -> Result<bool, String> {
        if time > self.req.to_time.wrapping_add(self.req.max_trip_s) {
            return Ok(false);
        }
        if from.previous_time().is_some_and(|previous| previous > time) {
            return Err("internal error in the multi-criteria router: a state is earlier than the one it comes from".into());
        }
        if time > self.departure.wrapping_add(self.req.max_trip_s) {
            return Ok(false);
        }
        let off_vehicle = from.off_vehicle();
        let (fare, progress) = self.charge(from);
        let consumed = fare.paid.wrapping_sub(fare.value);
        if consumed > self.req.max_fare {
            return Ok(false);
        }
        let stop_index = stop as usize;
        if !self.has_bag[stop_index] {
            self.has_bag[stop_index] = true;
            self.with_bag.push(stop);
        }
        let entry = Entry {
            id: u32::try_from(self.progress.len()).map_err(|_| "too many fare states")?,
            time,
            round: self.round,
            paid: fare.paid,
            consumed,
            value: fare.value,
            expiration: fare.expiration,
            number: fare.number,
        };
        let bag = &mut self.bags[stop_index];
        let best = list_add(&mut bag.best, entry);
        let ridden = off_vehicle && list_add(&mut bag.nt, entry);
        if best || ridden {
            self.progress.push(progress);
        }
        Ok(best || ridden)
    }

    /// `doOneRound`: `true` when a pattern is to be explored next round.
    fn do_one_round(&mut self) -> Result<bool, String> {
        // bestStatesBeforeRound: a copy of every bag's best states. R5
        // copies each list whole and, when boarding, skips the states
        // whose round is not the one before this (before anything else is
        // done with them); the copy here leaves those out, and takes the
        // time, the one other value boarding reads of a state. A stop
        // whose bag is made during the round has no copy in R5 and an
        // empty one here (`before_range` is emptied for every stop at the
        // start of the draw and written only for the stops with a bag):
        // nothing boards there either way.
        let mut before = std::mem::take(&mut self.before);
        before.clear();
        let previous = self.round - 1;
        for &s in &self.with_bag {
            let start = before.len() as u32;
            for e in &self.bags[s as usize].best {
                if e.round == previous {
                    before.push((e.id, e.time));
                }
            }
            self.before_range[s as usize] = (start, before.len() as u32);
        }
        let mut states = std::mem::take(&mut self.on_board);
        let done = self.ride_patterns(&before, &mut states);
        self.before = before;
        self.on_board = states;
        done?;
        self.do_transfers()?;
        self.mark_patterns();
        self.round += 1;
        Ok(!self.touched_patterns.is_empty())
    }

    /// The patterns of `doOneRound`.
    fn ride_patterns(
        &mut self,
        before: &[(u32, i32)],
        states: &mut Vec<u32>,
    ) -> Result<(), String> {
        let layer = self.layer;
        for pat in self.touched_patterns.ones() {
            if !self.allowed[pat] {
                continue;
            }
            let pattern = &layer.patterns[pat];
            states.clear();
            self.ride_through(pat, before)?;
            if let Some(table) = &self.schedules.tables[pat] {
                let mut riders = std::mem::take(&mut self.riders);
                let done = self.ride_timetable(pat, table, before, &mut riders);
                self.riders = riders;
                done?;
                continue;
            }
            if pattern.has_frequencies && !pattern.has_schedules {
                let mut riders = std::mem::take(&mut self.freq_riders);
                let done = self.ride_frequencies(pat, before, &mut riders);
                self.freq_riders = riders;
                done?;
                continue;
            }
            for (pos, &stop) in pattern.stops.iter().enumerate() {
                // Pass through closed calls without losing riders already on board.
                if pattern.dropoffs[pos] {
                    for &s in states.iter() {
                        let Slot {
                            trip, board_pos, ..
                        } = self.slot[s as usize];
                        // only scheduled trips are boarded here (a pattern of
                        // frequency-based trips alone is ridden by
                        // `ride_frequencies`, one with both is an error at the
                        // first boarding)
                        let sched = &pattern.trips[trip as usize];
                        let (arrival, board_time) = (
                            sched.arrivals()[pos],
                            sched.departures()[board_pos as usize],
                        );
                        // the memo of this boarding: `put` emptied it, and the
                        // pattern and the board time are the same until the
                        // next `put` for the state (the board time comes from
                        // the slot)
                        let mut memo = self.slot[s as usize].memo;
                        let added = self.add_state(
                            stop,
                            arrival,
                            FareFrom::Ride {
                                prior: (s, self.slot[s as usize].prior_time),
                                pattern: pat as i32,
                                board_time,
                                memo: &mut memo,
                            },
                        );
                        self.slot[s as usize].memo = memo;
                        if added? {
                            self.touched_stops.set(stop as usize);
                        }
                    }
                }
                if !pattern.pickups[pos] {
                    continue;
                }
                let (from, to) = self.before_range[stop as usize];
                for &(s, s_time) in &before[from as usize..to as usize] {
                    if pattern.has_frequencies && pattern.has_schedules {
                        return Err(
                            "the multi-criteria router does not support frequencies and \
                                    schedules in the same trip pattern"
                                .into(),
                        );
                    }
                    if pattern.has_schedules {
                        for (ti, t) in pattern.trips.iter().enumerate() {
                            if !self.active[t.service as usize] {
                                continue;
                            }
                            if t.departures()[pos] > s_time.wrapping_add(BOARD_SLACK) {
                                states.push(s);
                                self.put(s, s_time, ti as i32, pos as i32);
                                break;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// One pattern of [`McRaptor::ride_patterns`] whose trips all run by
    /// frequency (GTFS `frequencies.txt`).
    ///
    /// A state boards every trip of the pattern that runs on the date, each
    /// at its earliest departure from the state's stop over all the
    /// trip's frequency entries: entry `e` has vehicles leaving the stop at
    /// `start + offset + k * headway + departures[pos]` (`offset` the
    /// draw's Monte Carlo offset of the entry, `k >= 0`) up to
    /// `end + departures[pos]`, and the state takes the first of them at or
    /// after its time plus the board slack. Each such boarding is its own
    /// state on board ([`FreqRider`]), with its trip, board position and
    /// board time, and offers a state at every later stop of the pattern
    /// (the trip's travel time from the board position added to the board
    /// time). Several trips of one pattern can have different running
    /// times, so the one that leaves first need not arrive first: every
    /// one is ridden, and the dominating lists keep what is worth keeping.
    /// A state that boards again where the pattern comes back to its stop
    /// adds a new state on board and keeps the earlier one.
    ///
    /// R5 keeps a single boarding per state in maps where a later one
    /// replaces an earlier one, entry after entry and trip after trip, so
    /// that only the last entry of the last trip with a departure was
    /// ridden: a trip was not ridden before the start of its last period.
    fn ride_frequencies(
        &mut self,
        pat: usize,
        before: &[(u32, i32)],
        riders: &mut Vec<FreqRider>,
    ) -> Result<(), String> {
        let layer = self.layer;
        let pattern = &layer.patterns[pat];
        riders.clear();
        for (pos, &stop) in pattern.stops.iter().enumerate() {
            // Pass through closed calls without losing riders already on board.
            if pattern.dropoffs[pos] {
                for r in riders.iter_mut() {
                    let t = &pattern.trips[r.trip as usize];
                    let travel =
                        t.arrivals()[pos].wrapping_sub(t.departures()[r.board_pos as usize]);
                    let added = self.add_state(
                        stop,
                        r.board_time.wrapping_add(travel),
                        FareFrom::Ride {
                            prior: (r.s, r.s_time),
                            pattern: pat as i32,
                            board_time: r.board_time,
                            memo: &mut r.memo,
                        },
                    );
                    if added? {
                        self.touched_stops.set(stop as usize);
                    }
                }
            }
            if !pattern.pickups[pos] {
                continue;
            }
            let (from, to) = self.before_range[stop as usize];
            for &(s, s_time) in &before[from as usize..to as usize] {
                let earliest = s_time.wrapping_add(BOARD_SLACK);
                for (ti, t) in pattern.trips.iter().enumerate() {
                    if !self.active[t.service as usize] {
                        continue;
                    }
                    let mut first: Option<i32> = None;
                    for (e, f) in t.frequencies.iter().enumerate() {
                        let mut departure = f
                            .start
                            .wrapping_add(self.offsets.get(pat, ti, e))
                            .wrapping_add(t.departures()[pos]);
                        let latest = f.end.wrapping_add(t.departures()[pos]);
                        if earliest > latest {
                            continue;
                        }
                        if f.headway <= 0 {
                            return Err(format!(
                                "frequency of trip {} has headway {}",
                                t.trip_id, f.headway
                            ));
                        }
                        while departure < earliest {
                            departure = departure.wrapping_add(f.headway);
                        }
                        if departure > latest {
                            continue;
                        }
                        if first.is_none_or(|d| departure < d) {
                            first = Some(departure);
                        }
                    }
                    if let Some(board_time) = first {
                        riders.push(FreqRider {
                            s,
                            s_time,
                            trip: ti as u32,
                            board_pos: pos as u32,
                            board_time,
                            memo: None,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// One pattern of [`McRaptor::ride_patterns`] from its timetable: what
    /// the loop there does for a pattern that runs by schedule only (the
    /// frequency branches and the mixed-pattern error cannot be reached
    /// for it), reading the same times from the timetable.
    ///
    /// - Getting off: every trip is scheduled, so the state arrives at
    ///   `trip.arrivals[pos]` having boarded at
    ///   `trip.departures[board_pos]`; these are `arrivals[pos * n + k]`
    ///   and `departures[board_pos * n + k]` for the `k`-th running trip.
    /// - Getting on: R5 takes the first trip of the pattern, in its order,
    ///   that runs on the date and leaves the stop after the state's time
    ///   plus the slack. The timetable has the running trips in that
    ///   order: the first `k` with `departures[pos * n + k]` after it.
    ///
    /// R5 keeps the trip and the board position of the states on board in
    /// maps keyed by the state, where a later boarding of the same state
    /// replaces an earlier one, for every copy of the state on board. A
    /// state boards only at its own stop (the candidates at a position are
    /// the best states of that position's stop, each once), so that
    /// happens only where the pattern comes back to a stop. Here each
    /// state on board carries its own trip and boarding time
    /// ([`Rider`]), and a boarding at such a position rewrites those of
    /// the state's earlier copies, with their fare memo emptied.
    ///
    /// A state on board is left behind once it can only be refused for
    /// the rest of the pattern. R5 keeps it on board to the last stop and
    /// offers a new state at every stop. The state on board `s` is dropped
    /// at `pos` when all of these hold:
    ///
    /// 1. it boarded at the pattern's last visit to its stop, so the state
    ///    does not board again further on and its trip `k` (and the fare
    ///    of what it offers, its memo) is the same at every later
    ///    position. (A state that boarded at an earlier visit of a stop
    ///    the pattern comes back to stays on board whatever its time: a
    ///    second boarding there would change its trip.)
    /// 2. `pos >= settled[k]`: the arrivals of trip `k` do not decrease
    ///    from `pos` to the end of the pattern, so the state offered at
    ///    `pos` and at every later position `q` has a time
    ///    `arrivals[q * n + k] >= arrivals[pos * n + k]`.
    /// 3. one of:
    ///    - (a) its arrival at `pos` is later than `limit` (the end of the
    ///      window plus the longest trip, the same for the whole search):
    ///      `add_state` refuses such a state in its first statement;
    ///    - (b) with the fare list, its arrival at `pos` is not before the
    ///      time of `s` and either is later than the draw's `max_clock`
    ///      or the fare of what it offers, already worked out, is over
    ///      `max_fare`. The remaining arrivals will pass the chronology
    ///      check and fail the same time or fare test before insertion.
    ///    - (c) with the fare list and exact fares, its arrival at `pos` is
    ///      not before the time of `s` and it is shadowed: a state `a`
    ///      boarded the same trip `k` before it (it comes earlier in the
    ///      order of the states on board), at the last visit to its own
    ///      stop, and the fare `a` offers is no worse than the fare this
    ///      one offers ([`fare_no_worse`]). At `pos` and at every later
    ///      position both offer a state of the same time (the trip's
    ///      arrival), `a` first. Call the two states offered at a stop
    ///      `A` and `B`: `betterOrEqual(A, B)`, at every such stop. Then
    ///      offering `B` changes nothing:
    ///
    ///      - `betterOrEqual` is transitive when fares are exact (what is
    ///        paid less the value of the allowance is not a wrapped
    ///        number, [`FareCalculator::exact_within`]) since the value of
    ///        an allowance is never negative: with `X >= A` and `A >= B`,
    ///        by the first rule both times `X.paid <= A.paid - A.value <=
    ///        A.paid <= B.paid - B.value`; by the first then the second,
    ///        `X.paid <= A.paid - A.value <= B.paid - B.value` (`A` pays no
    ///        more and holds no less); by the second then the first,
    ///        `X.paid <= A.paid <= B.paid - B.value`; by the second both
    ///        times, each of its comparisons is transitive. The same shows
    ///        `A.paid - A.value <= B.paid - B.value`.
    ///      - No state of a list is better than or equal to another of the
    ///        same list: a state enters only after a scan of the whole
    ///        list that removed those it is better than or equal to and
    ///        found none better than or equal to it.
    ///      - If `A` was offered to a list, the list has from then on a
    ///        state `X >= A`: `A` itself or the state that refused it; and
    ///        `X` leaves a list only in the scan of a state `C >= X`,
    ///        which then enters (`C >= A`) or is refused by a state
    ///        `F >= C >= A` that stays.
    ///      - So when `B` is offered to that list, with `X >= A >= B`: its
    ///        scan stops at `X` at the latest, refused; and it removes
    ///        nothing on the way, for a state `O` with `B >= O` would have
    ///        `X >= O`, two states of one list.
    ///      - `A` and `B`, both off a vehicle, are offered to the same two
    ///        lists of the stop. When `A` is not offered to them, `B` is
    ///        also refused. Both respect chronology. They have the same
    ///        arrival time. Whenever the consumed fare of `A` exceeds
    ///        `max_fare`, so does that of `B`.
    ///      - When `a` has itself been left behind, by (a) or (b) its
    ///        offers would be refused on grounds that refuse `B` too, as
    ///        just shown, and by (c) it is shadowed by a state whose fare
    ///        is no worse than its own, hence than this one's.
    ///
    /// In every case the remaining states are offered in the same order.
    fn ride_timetable(
        &mut self,
        pat: usize,
        table: &Timetable,
        before: &[(u32, i32)],
        states: &mut Vec<Rider>,
    ) -> Result<(), String> {
        let layer = self.layer;
        let n = table.settled.len();
        let arrivals = table.times.arrivals();
        let departures = table.times.departures();
        // `add_state`'s first test
        let limit = self.req.to_time.wrapping_add(self.req.max_trip_s);
        let max_clock = self.departure.wrapping_add(self.req.max_trip_s);
        let max_fare = self.req.max_fare;
        let over =
            |memo: &Memo| matches!(memo, Some((f, _)) if f.paid.wrapping_sub(f.value) > max_fare);
        // (c): the fares that can shadow, per trip
        let shadowing = self.exact_fares.then_some(self.calc);
        let mut shadow = std::mem::take(&mut self.shadow);
        let mut shadow_trips = std::mem::take(&mut self.shadow_trips);
        for k in shadow_trips.drain(..) {
            shadow[k as usize].clear();
        }
        if shadow.len() < n {
            shadow.resize(n, Vec::new());
        }
        states.clear();
        let pattern = &layer.patterns[pat];
        for (pos, &stop) in pattern.stops.iter().enumerate() {
            let at = pos * n;
            // Pass through closed calls without losing riders already on board.
            if pattern.dropoffs[pos] {
                let mut kept = 0;
                for r in 0..states.len() {
                    let mut rider = states[r];
                    let k = rider.k as usize;
                    let arrival = arrivals[at + k];
                    if rider.at_last_visit
                        && pos as u32 >= table.settled[k]
                        && (arrival > limit
                            || (arrival >= rider.s_time
                                && (arrival > max_clock || over(&rider.memo) || rider.shadowed)))
                    {
                        continue;
                    }
                    let added = self.add_state(
                        stop,
                        arrival,
                        FareFrom::Ride {
                            prior: (rider.s, rider.s_time),
                            pattern: pat as i32,
                            board_time: rider.board_time,
                            memo: &mut rider.memo,
                        },
                    );
                    states[kept] = rider;
                    kept += 1;
                    if added? {
                        self.touched_stops.set(stop as usize);
                    }
                }
                states.truncate(kept);
            }
            if !pattern.pickups[pos] {
                continue;
            }
            let (from, to) = self.before_range[stop as usize];
            for &(s, s_time) in &before[from as usize..to as usize] {
                let earliest = s_time.wrapping_add(BOARD_SLACK);
                if let Some(k) = departures[at..at + n].iter().position(|&d| d > earliest) {
                    // `trip.departures[board_pos]` of the generic loop
                    let board_time = departures[at + k];
                    if table.revisit[pos] {
                        for earlier in states.iter_mut().filter(|r| r.s == s) {
                            earlier.k = k as u32;
                            earlier.board_time = board_time;
                            earlier.memo = None;
                        }
                    }
                    let at_last_visit = table.last_visit[pos];
                    let mut memo = None;
                    let mut shadowed = false;
                    if let Some(calc) = shadowing {
                        // The fare for the current boarding, reused at the
                        // first stop that needs it
                        let p = calc.ride(&self.progress[s as usize], pat as i32, board_time);
                        let f = calc.bounds(&p);
                        memo = Some((f, p));
                        if at_last_visit {
                            let seen = &mut shadow[k];
                            if seen.iter().any(|a| fare_no_worse(a, &f)) {
                                shadowed = true;
                            } else {
                                // this one shadows whatever those it is
                                // no worse than would (transitivity)
                                if seen.is_empty() {
                                    shadow_trips.push(k as u32);
                                }
                                seen.retain(|o| !fare_no_worse(&f, o));
                                seen.push(f);
                            }
                        }
                    }
                    states.push(Rider {
                        s,
                        s_time,
                        k: k as u32,
                        board_time,
                        at_last_visit,
                        shadowed,
                        memo,
                    });
                }
            }
        }
        self.shadow = shadow;
        self.shadow_trips = shadow_trips;
        Ok(())
    }

    /// The pattern scratch maps (`tripIndicesInPattern`,
    /// `boardStopPositionInPattern`) of scheduled trips: a later put
    /// replaces an earlier one (and forgets the fare kept for it).
    fn put(&mut self, s: u32, prior_time: i32, trip: i32, board_pos: i32) {
        let i = s as usize;
        let slot = Slot {
            trip,
            prior_time,
            board_pos,
            memo: None,
        };
        if self.slot.len() <= i {
            let empty = Slot {
                trip: 0,
                prior_time: 0,
                board_pos: 0,
                memo: None,
            };
            self.slot.resize(self.progress.len(), empty);
        }
        self.slot[i] = slot;
    }

    /// `doTransfers`.
    fn do_transfers(&mut self) -> Result<(), String> {
        let mut by_transfer = std::mem::replace(&mut self.by_transfer, Bits(Vec::new()));
        by_transfer.clear();
        let mut done = Ok(());
        'stops: for stop in self.touched_stops.ones() {
            // R5 walks from a copy of the stop's non-transfer states. A
            // state that walks is added with pattern -1, which goes to the
            // `best` list of its stop only: no non-transfer list changes
            // during the loop, and this one can be lent instead of copied.
            let Some(row) = self.transfers.row(stop) else {
                break;
            };
            let nt = std::mem::take(&mut self.bags[stop].nt);
            for e in &nt {
                for &(to, mm) in row {
                    let walk = (f64::from(mm) / self.req.walk_mms) as i32;
                    let time = e.time.wrapping_add(walk);
                    match self.add_state(to, time, FareFrom::Walk(*e)) {
                        Ok(true) => by_transfer.set(to as usize),
                        Ok(false) => {}
                        Err(err) => {
                            done = Err(err);
                            self.bags[stop].nt = nt;
                            break 'stops;
                        }
                    }
                }
            }
            self.bags[stop].nt = nt;
        }
        self.touched_stops.or(&by_transfer);
        self.by_transfer = by_transfer;
        done
    }

    /// `collateTravelTimes` with R5's collater
    /// (`InRoutingFareCalculator.getCollator`): per stop, the earliest
    /// state off a vehicle whose fare is within `max_fare`.
    fn collate(&self, times: &mut [i32]) {
        times.fill(UNREACHED);
        for &stop in &self.with_bag {
            let bag = &self.bags[stop as usize];
            if let Some(arrival) = bag
                .nt
                .iter()
                .filter(|e| e.paid <= self.req.max_fare)
                .map(|e| e.time)
                .min()
            {
                times[stop as usize] = arrival.wrapping_sub(self.departure);
            }
        }
    }
}
