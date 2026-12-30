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

mod bags;
mod frequency;
mod scheduled;
#[cfg(test)]
mod tests;
mod through;
mod timetable;

use super::bitset::BitSet;
use super::layer::TransitLayer;
use super::raptor::{Offsets, UNREACHED};
use crate::fares::{FareBounds, FareCalculator, FareProgress};
use crate::jcompat::{double_hash, objects_hash, MersenneTwister};
use crate::transit::{PATTERNS_PER_CHECK, RECORDS_PER_CHECK};
use crate::{CancelToken, RouteError};
pub(super) use bags::Bags;
use frequency::FrequencyScan;
use scheduled::ScheduledScan;
pub(crate) use timetable::Schedules;
use timetable::Service;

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

impl McRequest {
    /// Transfer costs are nonnegative i32 millimetres. Use the same
    /// conversion as do_transfers and the outermost arrival cutoff.
    fn walks_fit_clock(&self) -> bool {
        let longest = (f64::from(i32::MAX) / self.walk_mms) as i32;
        self.to_time
            .checked_add(self.max_trip_s)
            .and_then(|limit| limit.checked_add(longest))
            .is_some()
    }
}

/// Comparisons use the fare at this stop. Consumed fare excludes
/// transferable credit that may still reduce the final cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// A round reads the previous states in insertion order. Each draw
/// reuses these buffers. The schedule and the fare policy stay immutable.
struct Round {
    patterns: BitSet,
    transfer_origins: BitSet,
    before: Vec<(u32, i32)>,
    on_board: Vec<u32>,
    scheduled: ScheduledScan,
    frequency: FrequencyScan,
}

impl Round {
    fn new(layer: &TransitLayer) -> Self {
        Self {
            patterns: BitSet::new(layer.patterns.len()),
            transfer_origins: BitSet::new(layer.stop_ids.len()),
            before: Vec::new(),
            on_board: Vec::new(),
            scheduled: ScheduledScan::default(),
            frequency: FrequencyScan::default(),
        }
    }
}

/// The router. Build it once per origin (it holds the per-draw state).
pub(super) struct McRaptor<'a> {
    layer: &'a TransitLayer,
    transfers: &'a crate::transit::speed::Transfers,
    schedules: &'a Schedules,
    req: &'a McRequest,
    calc: &'a FareCalculator,
    offsets: Offsets,
    // per draw
    /// Per accepted entry, indexed by its ID for the current draw.
    progress: Vec<FareProgress>,
    bags: &'a mut Bags,
    /// Each stop's slice of the previous round, empty before any boarding.
    before_range: Vec<(u32, u32)>,
    /// With the fare list, [`FareCalculator::exact_within`] the rides of
    /// a search: `ride_timetable` may then leave shadowed states behind.
    exact_fares: bool,
    touched_stops: BitSet,
    round: i32,
    departure: i32,
    /// Per pattern scratch: the latest (trip, board position) of a
    /// scheduled trip put for a state, by fare progress index.
    slot: Vec<Slot>,
}

impl<'a> McRaptor<'a> {
    pub(super) fn new(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        schedules: &'a Schedules,
        req: &'a McRequest,
        calc: &'a FareCalculator,
        bags: &'a mut Bags,
    ) -> Self {
        let n_stops = layer.stop_ids.len();
        bags.prepare(n_stops);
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
            schedules,
            req,
            calc,
            offsets: Offsets::with_plan(schedules.draw_plan.clone(), offsets_mt),
            progress: Vec::new(),
            bags,
            before_range: vec![(0, 0); n_stops],
            exact_fares,
            touched_stops: BitSet::new(n_stops),
            round: 0,
            departure: 0,
            slot: Vec::new(),
        }
    }

    /// Send stop durations for each draw, in sampling order.
    pub(super) fn route(
        &mut self,
        access: &[(u32, i32)],
        cancel: &CancelToken,
        mut sink: impl FnMut(usize, &[i32]),
    ) -> Result<(), RouteError> {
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
        let mut scratch = Round::new(self.layer);
        for (index, dep) in deps.into_iter().enumerate() {
            cancel.check()?;
            self.departure = dep;
            self.offsets.randomize(cancel)?;
            self.bags.reset(&mut self.before_range, cancel)?;
            self.progress.clear();
            self.touched_stops.clear();
            self.round = 0;
            for (i, &(stop, t)) in access.iter().enumerate() {
                cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
                if self.add_state(stop, dep.wrapping_add(t), FareFrom::Access)? {
                    self.touched_stops.set(stop as usize);
                }
            }
            self.mark_patterns(&mut scratch.patterns, cancel)?;
            self.round += 1;
            while self.do_one_round(&mut scratch, cancel)? {
                cancel.check()?;
            }
            cancel.check()?;
            self.collate(&mut times);
            cancel.check()?;
            sink(index, &times);
        }
        cancel.check()
    }

    fn mark_patterns(
        &mut self,
        patterns: &mut BitSet,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        patterns.clear();
        for (i, stop) in self.touched_stops.ones().enumerate() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            for (j, &pattern) in self.layer.patterns_for_stop[stop].iter().enumerate() {
                cancel.check_every(j + 1, RECORDS_PER_CHECK)?;
                patterns.set(pattern as usize);
            }
        }
        self.touched_stops.clear();
        Ok(())
    }

    /// A boarding has one fare across all its alighting stops.
    /// Walks and through services keep their existing transfer rights.
    #[inline(always)]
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
    // Specialize each source at its call site to avoid materializing
    // the whole fare transition for every visited stop.
    #[inline(always)]
    fn add_state(&mut self, stop: u32, time: i32, from: FareFrom<'_>) -> Result<bool, RouteError> {
        if time > self.req.to_time.wrapping_add(self.req.max_trip_s) {
            return Ok(false);
        }
        if from.previous_time().is_some_and(|previous| previous > time) {
            return Err(RouteError::Invalid(
                "internal error in the multi-criteria router: a state is earlier than the one it comes from".into(),
            ));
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
        let entry = Entry {
            id: u32::try_from(self.progress.len())
                .map_err(|_| RouteError::Invalid("too many fare states".into()))?,
            time,
            round: self.round,
            paid: fare.paid,
            consumed,
            value: fare.value,
            expiration: fare.expiration,
            number: fare.number,
        };
        let accepted = self.bags.add(stop, entry, off_vehicle);
        if accepted {
            self.progress.push(progress);
        }
        Ok(accepted)
    }

    /// `doOneRound`: `true` when a pattern is to be explored next round.
    fn do_one_round(
        &mut self,
        scratch: &mut Round,
        cancel: &CancelToken,
    ) -> Result<bool, RouteError> {
        // Only the preceding round can board. Snapshot its IDs and clocks
        // before any new arrivals change the lists. Stops first reached
        // during this round still have an empty slice.
        let before = &mut scratch.before;
        before.clear();
        let previous = self.round - 1;
        for (i, bag) in self.bags.active().iter().enumerate() {
            let s = bag.stop;
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            let start = before.len() as u32;
            for e in &bag.best {
                if e.round == previous {
                    before.push((e.id, e.time));
                }
            }
            self.before_range[s as usize] = (start, before.len() as u32);
        }
        self.ride_patterns(scratch, cancel)?;
        if self.round as usize >= self.req.max_rides {
            // A transfer can improve only the list for the next boarding.
            // Final durations use alightings. Keep the original error path
            // if adding a walk can wrap the clock and violate chronology.
            if !self.req.walks_fit_clock() {
                self.do_transfers(&mut scratch.transfer_origins, cancel)?;
            }
            return Ok(false);
        }
        self.do_transfers(&mut scratch.transfer_origins, cancel)?;
        self.mark_patterns(&mut scratch.patterns, cancel)?;
        self.round += 1;
        Ok(!scratch.patterns.is_empty())
    }

    fn ride_patterns(
        &mut self,
        scratch: &mut Round,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        let layer = self.layer;
        let before = &scratch.before;
        let states = &mut scratch.on_board;
        for (i, pat) in scratch.patterns.ones().enumerate() {
            cancel.check_every(i, PATTERNS_PER_CHECK)?;
            if !self.schedules.allowed[pat] {
                continue;
            }
            let pattern = &layer.patterns[pat];
            states.clear();
            self.ride_through(pat, before, cancel)?;
            match &self.schedules.tables[pat] {
                Service::Scheduled(table) => {
                    self.ride_timetable(pat, table, before, &mut scratch.scheduled, cancel)?;
                    continue;
                }
                Service::Frequency(templates) => {
                    self.ride_frequencies(pat, templates, before, &mut scratch.frequency, cancel)?;
                    continue;
                }
                Service::Direct => {}
            }
            for (pos, &stop) in pattern.stops.iter().enumerate() {
                cancel.check_every(pos + 1, RECORDS_PER_CHECK)?;
                // Pass through closed calls without losing riders already on board.
                if pattern.dropoffs[pos] {
                    for (i, &s) in states.iter().enumerate() {
                        cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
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
                        return Err(RouteError::Invalid(
                            "the multi-criteria router does not support frequencies and \
                                    schedules in the same trip pattern"
                                .into(),
                        ));
                    }
                    if pattern.has_schedules {
                        for (ti, t) in pattern.trips.iter().enumerate() {
                            cancel.check_every(ti + 1, RECORDS_PER_CHECK)?;
                            if !self.schedules.active[t.service as usize] {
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

    /// Walk only from stops reached on board. Snapshot the marks
    /// before adding transfer destinations. A walk can change the best
    /// list but never the non-transfer list, even on a self transfer.
    fn do_transfers(
        &mut self,
        origins: &mut BitSet,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        origins.copy_from(&self.touched_stops);
        for (i, stop) in origins.ones().enumerate() {
            cancel.check_every(i, RECORDS_PER_CHECK)?;
            let row = self.transfers.row(stop).ok_or(RouteError::Cancelled)?;
            for i in 0..self.bags.alightings(stop).len() {
                let e = self.bags.alightings(stop)[i];
                for (j, &(to, mm)) in row.iter().enumerate() {
                    cancel.check_every(j + 1, RECORDS_PER_CHECK)?;
                    let walk = (f64::from(mm) / self.req.walk_mms) as i32;
                    let time = e.time.wrapping_add(walk);
                    if self.add_state(to, time, FareFrom::Walk(e))? {
                        self.touched_stops.set(to as usize);
                    }
                }
            }
        }
        Ok(())
    }

    /// `collateTravelTimes` with R5's collater
    /// (`InRoutingFareCalculator.getCollator`): per stop, the earliest
    /// state off a vehicle whose fare is within `max_fare`.
    fn collate(&self, times: &mut [i32]) {
        times.fill(UNREACHED);
        for bag in self.bags.active() {
            let stop = bag.stop;
            if let Some(arrival) = bag
                .alightings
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
