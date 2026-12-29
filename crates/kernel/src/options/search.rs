// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The multi-criteria round-based search of [`trip_options`](crate::trip_options):
//! McRAPTOR (Delling, Pajor and Werneck, "Round-Based Public Transit
//! Routing", 2012) from one departure minute, with Pareto bags of labels
//! (arrival time, rides, seconds on foot, fare state) at every stop.
//!
//! # The trips searched
//!
//! A trip is an access leg to a stop, rides and walks between stops (at most
//! one walk between two rides, from the transfer tables), and an egress leg
//! from the stop of the last ride, as in R5's routers. The chosen timing
//! policy sets the passenger's readiness at a stop. A ride is taken on
//! the vehicle that reaches the alighting stop
//! first, the earlier departure on a tie (the "first vehicle" of RAPTOR
//! where vehicles do not overtake each other; where they do, the one that
//! gets there first). An explicit GTFS continuation can make a later vehicle
//! preferable. Its distinct downstream destinations are scanned separately.
//!
//! On frequency services, `exact_times = 1` supplies scheduled departures.
//! Otherwise an opted-in passenger uses an estimated boarding based on
//! half a headway or a full interval. Both are monotone in readiness,
//! so later arrivals cannot improve a boarding on the same entry.
//! There are no random draws in this search.
//!
//! # Dominance
//!
//! Label `a` dominates label `b` at a stop when every way `b` can continue
//! can be followed from `a` at least as well on every criterion: `a` is
//! there no later (later rides are then boarded no later and reach every
//! stop no later), has ridden no more often (so it may ride as much more),
//! has walked no more (with the walking criterion), and its fare state is
//! at least as good for every continuation (`FareModel::dominates`); and
//! `b` is not a state off a vehicle when `a` is not (only those may walk to
//! another stop or leave for the destination). Dominated labels are dropped
//! (the weak form: of two equal labels the first stays), and a label is not
//! kept when a trip already found to the destination dominates any trip it
//! could become (target pruning, with lower bounds of each criterion).
//!
//! At the destination the trips are compared on the chosen criteria only;
//! of trips equal on those the one with the least (total time, transfers,
//! seconds on foot, fare) in that order is kept, counting only the values
//! the search tracks (walking with the walking criterion, fare with a fare
//! structure and the fare criterion or a fare limit). The result per
//! departure minute is the exact Pareto set of the trips above, one trip per
//! vector of values (which `Network::coarse_frontier` then filters at the
//! resolution the values are reported at).

mod frequency;
mod frontier;
mod linked;
mod periods;
mod reverse;
pub(crate) use reverse::DepartureTable;
mod sweep;
use super::bounds::{Bounds, INF};
use super::Criteria;
use crate::fares::incremental::{FareModel, FareState};
use crate::transit::bitset::BitSet;
use crate::transit::layer::TransitLayer;
use crate::transit::links::Runs;
use crate::CancelToken;
pub(crate) use frequency::frequency_board;
use frequency::Boarding;
use std::sync::{Arc, Mutex};

/// No label.
pub(crate) const NONE: u32 = u32::MAX;

impl Config {
    fn time_only(&self) -> bool {
        self.criteria
            == Criteria {
                time: true,
                ..Criteria::default()
            }
    }

    // A single time optimum can use a secondary ordering. Explicit
    // multi-criterion searches keep their own Pareto objectives.
    fn walk_ties(&self) -> bool {
        self.timing.prefer_less_walking && self.time_only()
    }

    /// The smallest upfront delay in a static boarding bound. The
    /// expected wait may begin on the last excluded scheduled second.
    pub(super) fn boarding_delay_bound(&self) -> i32 {
        i32::from(
            self.timing
                .board_slack_s
                .min(self.timing.transfer_slack_s)
                .saturating_sub(1),
        )
    }

    // Scheduled departures must be strictly later than this instant.
    fn earliest(&self, from: &Label) -> i32 {
        let delay = if from.rides == 0 {
            self.timing.board_slack_s
        } else {
            self.timing.transfer_slack_s
        };
        from.time.saturating_add(i32::from(delay) - 1)
    }
}

/// What a search needs besides the access, egress and departure.
#[derive(Clone, Copy)]
pub(crate) struct Config {
    pub(crate) timing: super::TimingPolicy,
    pub(crate) max_rides: usize,
    /// Trip limit, seconds: no stop is reached at or after `departure +
    /// max_t`, and no trip arrives after it (as in R5's RAPTOR and in the
    /// itinerary planner).
    pub(crate) max_t: i32,
    /// `(int)(walkSpeed * 1000)`, mm/s, for the walks between stops.
    pub(crate) walk_mms: i32,
    /// Inclusive maximum distance between stops in millimetres.
    pub(crate) max_transfer_mm: i32,
    pub(crate) criteria: Criteria,
    /// Highest total fare, cents (`i32::MAX`: none).
    pub(crate) max_fare: i32,
}

/// How a pattern's running trips are boarded.
#[derive(Debug, Clone)]
pub(crate) struct PatternRun {
    /// Running scheduled trips (indices into `pattern.trips`), in order.
    pub(crate) sched: Box<[u32]>,
    /// Running frequency-based trips.
    pub(crate) freq: Box<[u32]>,
    /// Optional time spans for the general boarding scan.
    periods: periods::Periods,
    /// The first vehicle that can be boarded reaches every later stop
    /// first: scheduled trips that never overtake each other (departures
    /// and arrivals in order at every stop), or a single frequency-based
    /// trip.
    fifo: bool,
    /// All active trips permit the same published endpoints.
    strict_fifo: bool,
    /// A strict search can skip a whole set of unscheduled periods.
    any_exact_period: bool,
}

/// Only pattern/trip indices and admissible lower-bound edges survive a
/// query. The key compares exact masks, so dates with the same services
/// may share work without storing a date or any passenger information.
#[derive(Clone, Default)]
pub(crate) struct Cache(Arc<Mutex<Option<Index>>>);

struct Index {
    allowed: Vec<bool>,
    active: Vec<bool>,
    equal_stops: bool,
    transfer_rate: Option<crate::transit::station::Rate>,
    walk_mms: i32,
    max_transfer_mm: i32,
    runs: Arc<[Option<PatternRun>]>,
    links: Arc<Runs>,
    graph: Option<Arc<super::bounds::Graph>>,
}

impl Index {
    fn matches(
        &self,
        allowed: &[bool],
        active: &[bool],
        cfg: &Config,
        transfers: &crate::transit::speed::Transfers,
    ) -> bool {
        self.equal_stops == cfg.timing.equal_stops
            && self.transfer_rate == transfers.rate()
            && self.walk_mms == cfg.walk_mms
            && self.max_transfer_mm == cfg.max_transfer_mm
            && self.active == active
            && self.allowed == allowed
    }

    fn payload(&self) -> usize {
        std::mem::size_of_val(&*self.runs)
            + self
                .runs
                .iter()
                .flatten()
                .map(|r| (r.sched.len() + r.freq.len()) * size_of::<u32>() + r.periods.payload())
                .sum::<usize>()
            + self.links.payload()
            + self.allowed.capacity()
            + self.active.capacity()
            + self.graph.as_ref().map_or(0, |g| g.payload())
    }
}

/// Per-stop allowance charged on street connections. Mapped stations
/// already have indoor traversal costs and never pay this allowance.
pub(crate) fn station_costs(layer: &TransitLayer, timing: super::TimingPolicy) -> Vec<i32> {
    if timing.subway_access_s == 0 {
        Vec::new()
    } else {
        layer
            .patterns_for_stop
            .iter()
            .enumerate()
            .map(|(stop, patterns)| {
                if !layer.mapped_station(stop)
                    && !(timing.osm_boarding_links && layer.metro_ref[stop] != 0)
                    && !patterns.is_empty()
                    && patterns
                        .iter()
                        .all(|&p| matches!(layer.patterns[p as usize].route_type, 1 | 500..=699))
                {
                    i32::from(timing.subway_access_s)
                } else {
                    0
                }
            })
            .collect()
    }
}

/// The network side of a search, built once per call.
pub(crate) struct Network<'a> {
    pub(crate) layer: &'a TransitLayer,
    pub(crate) transfers: &'a crate::transit::speed::Transfers,
    pub(crate) fare: Option<FareModel<'a>>,
    pub(crate) runs: Arc<[Option<PatternRun>]>,
    pub(crate) links: Arc<Runs>,
    /// Indexed by stop only when the caller requests station times.
    pub(crate) station: std::borrow::Cow<'a, [i32]>,
    pub(crate) cfg: Config,
    /// The graph of the lower bounds (`None`: no bounds).
    pub(crate) graph: Option<Arc<super::bounds::Graph>>,
}

impl<'a> Network<'a> {
    /// A time-only fallback for an empty strict cell. The search index
    /// and optimistic bounds include every vehicle under either policy.
    /// Only event admission changes. This view cannot carry fare state.
    pub(crate) fn with_estimates(&self) -> Option<Network<'_>> {
        if self.cfg.timing.allow_estimates || self.fare.is_some() {
            return None;
        }
        let mut cfg = self.cfg;
        cfg.timing.allow_estimates = true;
        Some(Network {
            layer: self.layer,
            transfers: self.transfers,
            fare: None,
            cfg,
            runs: self.runs.clone(),
            links: self.links.clone(),
            graph: self.graph.clone(),
            station: std::borrow::Cow::Borrowed(&self.station),
        })
    }

    /// `allowed[p]`: pattern `p` is of a mode asked for; `active[s]`:
    /// service `s` runs on the date. Errors on a frequency entry with a
    /// headway that is not positive (R5 fails such a network too).
    pub(crate) fn new(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        allowed: &[bool],
        active: &[bool],
        fare: Option<FareModel<'a>>,
        cfg: Config,
        cache: &Cache,
    ) -> Result<Self, String> {
        let station = station_costs(layer, cfg.timing);
        // A miss computes outside the lock. Racing writers may replace
        // the cached value, never an index in use by another search.
        if let Ok(guard) = cache.0.lock() {
            if let Some(hit) = guard
                .as_ref()
                .filter(|x| x.matches(allowed, active, &cfg, transfers))
            {
                return Ok(Network {
                    station: station.into(),
                    layer,
                    transfers,
                    fare,
                    cfg,
                    runs: Arc::clone(&hit.runs),
                    links: Arc::clone(&hit.links),
                    graph: hit.graph.clone(),
                });
            }
        }
        if let Some((trip, h)) = layer.non_positive_headway() {
            return Err(format!(
                "trip '{trip}' runs by frequency with a headway_secs of {h}, which cannot be \
                 boarded"
            ));
        }
        let runs = layer
            .patterns
            .iter()
            .enumerate()
            .map(|(pi, p)| {
                if !allowed[pi] {
                    return None;
                }
                let mut sched = Vec::new();
                let mut freq = Vec::new();
                for (ti, t) in p.trips.iter().enumerate() {
                    if !active[t.service as usize] || t.departures().len() != p.stops.len() {
                        continue;
                    }
                    if t.is_frequency() {
                        freq.push(ti as u32);
                    } else {
                        sched.push(ti as u32);
                    }
                }
                if sched.is_empty() && freq.is_empty() {
                    return None;
                }
                // Recheck monotonicity on the selected clocks, including
                // interpolated ones. Equal evidence across vehicles means
                // strict routing can reject an entire call at a time.
                let fifo = if freq.is_empty() {
                    sched.windows(2).all(|w| {
                        let (a, b) = (&p.trips[w[0] as usize], &p.trips[w[1] as usize]);
                        let shared = a.times.shared() && b.times.shared();
                        if cfg.timing.equal_stops
                            && (!a.evidence.is_empty() || !b.evidence.is_empty())
                        {
                            (0..p.stops.len()).all(|i| {
                                a.clock(i, true, true) <= b.clock(i, true, true)
                                    && (shared
                                        || a.clock(i, false, true) <= b.clock(i, false, true))
                            })
                        } else {
                            a.departures()
                                .iter()
                                .zip(b.departures())
                                .all(|(x, y)| x <= y)
                                && (shared
                                    || a.arrivals().iter().zip(b.arrivals()).all(|(x, y)| x <= y))
                        }
                    })
                } else {
                    sched.is_empty() && freq.len() == 1
                };
                let fifo = fifo && !layer.changes.needs_all_trips(&p.stops);
                let strict_fifo =
                    fifo && sched.windows(2).all(|w| {
                        p.trips[w[0] as usize].evidence == p.trips[w[1] as usize].evidence
                    }) && freq
                        .iter()
                        .all(|&t| p.trips[t as usize].frequencies.iter().all(|f| f.exact));
                let any_exact_period = freq
                    .iter()
                    .any(|&t| p.trips[t as usize].frequencies.iter().any(|f| f.exact));
                let periods = periods::Periods::new(p, &mut freq, cfg.timing.equal_stops);
                Some(PatternRun {
                    any_exact_period,
                    periods,
                    sched: sched.into_boxed_slice(),
                    freq: freq.into_boxed_slice(),
                    fifo,
                    strict_fifo,
                })
            })
            .collect();
        let mut net = Network {
            station: station.into(),
            layer,
            transfers,
            fare,
            runs,
            links: Arc::new(Runs::new(layer, allowed, active)),
            cfg,
            graph: None,
        };
        net.graph = super::bounds::Graph::new(&net).map(Arc::new);
        let entry = Index {
            allowed: allowed.to_vec(),
            active: active.to_vec(),
            equal_stops: net.cfg.timing.equal_stops,
            transfer_rate: net.transfers.rate(),
            walk_mms: net.cfg.walk_mms,
            max_transfer_mm: net.cfg.max_transfer_mm,
            runs: Arc::clone(&net.runs),
            links: Arc::clone(&net.links),
            graph: net.graph.clone(),
        };
        if !net.transfers.cancelled() && entry.payload() <= 16 * 1024 * 1024 {
            if let Ok(mut guard) = cache.0.lock() {
                *guard = Some(entry);
            }
        }
        Ok(net)
    }

    pub(crate) fn connection(&self, stop: u32) -> i32 {
        self.station.get(stop as usize).copied().unwrap_or(0)
    }

    fn track_fare(&self) -> bool {
        self.fare.is_some()
    }

    /// A table duration may be optimistic when an entrance, turn or
    /// stair changes the directed walk connecting these two platforms.
    pub(crate) fn replay_transfer(&self, from: u32, to: u32) -> bool {
        self.cfg.timing.replay_walks()
            || self.transfers.fractional_from(from)
            || self.layer.mapped_station(from as usize)
            || self.layer.mapped_station(to as usize)
    }

    pub(crate) fn transfer_seconds(&self, from: u32, to: u32, street: i32) -> i32 {
        street
            .saturating_add(self.connection(from))
            .saturating_add(self.connection(to))
    }

    /// The trips of an exact frontier (`arrivals`, as [`Search::run`]
    /// returns them) still kept when time on foot is compared in steps of
    /// `walk_res` seconds and total time in steps of `time_res` seconds
    /// (1: exact): a value `v` counts as `round(v / res)` (half up), and a
    /// trip is dropped when another one's coarse values on the chosen
    /// criteria are no worse and either better on one of them or equal on
    /// all with exact ranking values (total time, transfers, time on foot,
    /// fare) that come first. The kept trips keep their exact values; the
    /// order is kept.
    ///
    /// Filtering the exact frontier is enough. Rounding is monotone, so a
    /// trip that some trip `b` dominates exactly is dominated or matched by
    /// `b` in coarse values too, with `b` ranked first; and each trip off
    /// the exact frontier is dominated by one on it. So the coarse values
    /// left are exactly the coarse Pareto set of all the trips: rounding
    /// creates no dominance that is not there in coarse terms and hides
    /// none (the tests check this against the enumeration of every trip).
    pub(crate) fn coarse_frontier(
        &self,
        arrivals: &[Arrival],
        walk_res: i32,
        time_res: i32,
    ) -> Vec<Arrival> {
        let c = &self.cfg.criteria;
        let fare_tracked = self.track_fare();
        let round = |v: i32, r: i32| -> i64 {
            let (v, r) = (i64::from(v), i64::from(r.max(1)));
            (v + r / 2).div_euclid(r)
        };
        let vals: Vec<([i64; 4], [i64; 4])> = arrivals
            .iter()
            .map(|a| {
                let full = [
                    i64::from(a.total),
                    i64::from(a.transfers()),
                    if c.walk { i64::from(a.walk) } else { 0 },
                    if fare_tracked { i64::from(a.fare) } else { 0 },
                ];
                let coarse = [
                    if c.time { round(a.total, time_res) } else { 0 },
                    if c.transfers { full[1] } else { 0 },
                    if c.walk { round(a.walk, walk_res) } else { 0 },
                    if c.fare { full[3] } else { 0 },
                ];
                (coarse, full)
            })
            .collect();
        let beats = |b: usize, a: usize| {
            let (cb, fb) = vals[b];
            let (ca, fa) = vals[a];
            (0..4).all(|k| cb[k] <= ca[k]) && (cb != ca || (fb, b) < (fa, a))
        };
        (0..arrivals.len())
            .filter(|&a| !(0..arrivals.len()).any(|b| b != a && beats(b, a)))
            .map(|a| arrivals[a])
            .collect()
    }
}

/// How a label was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The access leg, `secs` long.
    Access,
    /// A ride of `pattern` boarded at position `board_pos` at `board_time`
    /// and left at `alight_pos` (the label's stop and time). `expected`:
    /// on a frequency-based vehicle without `exact_times`, whose
    /// `board_time` is an expected time, not a scheduled departure.
    Ride {
        trip: u32,
        pattern: u32,
        board_pos: u32,
        alight_pos: u32,
        board_time: i32,
        expected: bool,
    },
    /// A walk from the stop of the label behind.
    Transfer,
}

/// A label: a partial trip at a stop.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Label {
    pub(crate) time: i32,
    pub(crate) walk: i32,
    pub(crate) fare: FareState,
    pub(crate) rides: u32,
    pub(crate) stop: u32,
    pub(crate) back: u32,
    pub(crate) step: Step,
    /// Previous live label in this stop's Pareto set. This list is
    /// independent of the immutable journey predecessor in `back`.
    /// Active links point strictly backwards or to `NONE`. A self
    /// link marks an inactive record retained for path recovery.
    next: u32,
}

impl Label {
    /// The same boarding spans both trips of a linked service.
    pub(crate) fn stay_seated(self, arena: &[Label]) -> bool {
        self.back != NONE
            && self.rides == arena[self.back as usize].rides
            && matches!(self.step, Step::Ride { .. })
            && matches!(arena[self.back as usize].step, Step::Ride { .. })
    }

    /// Recover the last vehicle and its actual alighting clock even
    /// after a walk. The predecessor of a transfer is always a ride.
    fn alighted(self, arena: &[Label]) -> Option<(u32, i32, u32, u32)> {
        let l = match self.step {
            Step::Access => return None,
            Step::Ride { .. } => self,
            Step::Transfer => arena[self.back as usize],
        };
        match l.step {
            Step::Ride { pattern, trip, .. } => Some((l.stop, l.time, pattern, trip)),
            _ => unreachable!("a transfer follows a ride"),
        }
    }

    fn is_ride(&self) -> bool {
        matches!(self.step, Step::Ride { .. })
    }
}

/// A trip to the destination found by a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Arrival {
    /// Door to door, seconds from the departure minute.
    pub(crate) total: i32,
    /// Total fare, cents (0 without fares).
    pub(crate) fare: i32,
    pub(crate) rides: u32,
    /// Seconds on foot.
    pub(crate) walk: i32,
    /// The label at the last ride's stop, or `NONE` for the direct trip.
    pub(crate) label: u32,
    /// The egress stop's entry in the egress list.
    pub(crate) egress: u32,
}

impl Arrival {
    pub(crate) fn transfers(&self) -> u32 {
        self.rides.saturating_sub(1)
    }
}

/// A leg of an access or egress list: a stop, the seconds to or from it,
/// and the seconds of those on foot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StopLeg {
    pub(crate) stop: u32,
    pub(crate) secs: i32,
    pub(crate) walk: i32,
}

/// A riding traveller in a pattern scan.
#[derive(Debug, Clone, Copy)]
struct Riding {
    src: u32,
    /// Index into `pattern.trips`.
    trip: u32,
    /// For a frequency-based trip, its expected start: arrivals are `vs +`
    /// the template times. 0 for a scheduled trip.
    vs: i32,
    board_pos: u32,
    board_time: i32,
    /// `board_time` is an expected time (see [`Step::Ride`]).
    expected: bool,
    fare: FareState,
    walk: i32,
    rides: u32,
}

/// Counters of one search, for measuring.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Stats {
    pub(crate) labels: u64,
    pub(crate) max_bag: u64,
    pub(crate) rounds: u64,
}

/// Exact street seconds for one directed transfer, before allowances.
pub(crate) type Correction = ((u32, u32), i32);

/// Reused buffers of one thread's searches.
#[derive(Default)]
pub(crate) struct Search {
    /// Exact seconds on the transfer arcs examined for this pair only.
    pub(crate) transfer_times: std::collections::HashMap<(u32, u32), i32>,
    pub(crate) arena: Vec<Label>,
    /// Newest active label per stop, or `NONE`. Links use arena IDs.
    heads: Vec<u32>,
    /// In a pair search, the index of the stop's egress leg. During
    /// a shared departure, its earliest alighting label. `NONE` if absent.
    egress_at: Vec<u32>,
    dest: Dest,
    /// Ranges into the current round's live labels in insertion order,
    /// grouped by stop. Stop blocks need no particular global order.
    marked_at: Vec<(u32, u32)>,
    marked_by_stop: Vec<u32>,
    riding: Vec<Riding>,
    /// Boarding time, trip, template offset, frequency and estimated flags.
    candidates: Vec<(i32, u32, i32, bool, bool)>,
    pub(crate) stats: Stats,
}

/// The trips to the destination kept so far, with their values.
#[derive(Default)]
struct Dest {
    trips: Vec<Arrival>,
    values: Vec<([i64; 4], [i64; 4])>,
}

/// What a label could at best become at the destination.
struct Bound {
    total: i64,
    rides: i64,
    walk: i64,
    fare: i64,
}

/// A departure probe. For a deadline, waiting in a queue or on a
/// platform cannot make a late label feasible. Keep the end inclusive.
#[derive(Clone, Copy)]
pub(crate) struct Probe<'a> {
    pub ceiling: Option<&'a DepartureTable>,
    pub departure: i32,
    pub deadline: Option<i32>,
}

enum Target<'a> {
    Pair {
        bounds: &'a Bounds,
        egress: &'a [StopLeg],
        direct: Option<(i32, i32)>,
    },
    Group(&'a Bounds),
}

impl Search {
    /// The Pareto set of trips leaving at `departure` (clock seconds):
    /// `access` and `egress` legs, and the direct trip `(seconds, seconds
    /// on foot)` if any. Arrivals in the order kept; their labels stay in
    /// [`Search::arena`] until the next call.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        &mut self,
        net: &Network,
        probe: Probe,
        access: &[StopLeg],
        egress: &[StopLeg],
        direct: Option<(i32, i32)>,
        bounds: &Bounds,
        cancel: &CancelToken,
    ) -> Vec<Arrival> {
        self.run_inner(
            net,
            probe,
            access,
            Target::Pair {
                bounds,
                egress,
                direct,
            },
            cancel,
        )
    }

    /// Group searches retain an alighting label per stop in the same
    /// workspace used for the single pair's egress index.
    fn run_inner(
        &mut self,
        net: &Network,
        probe: Probe,
        access: &[StopLeg],
        target: Target<'_>,
        cancel: &CancelToken,
    ) -> Vec<Arrival> {
        let group = matches!(target, Target::Group(_));
        let (bounds, egress, direct) = match target {
            Target::Pair {
                bounds,
                egress,
                direct,
            } => (bounds, egress, direct),
            Target::Group(bounds) => (bounds, &[][..], None),
        };
        let n_stops = net.layer.stop_ids.len();
        if self.heads.len() != n_stops {
            self.heads = vec![NONE; n_stops];
            self.egress_at = vec![NONE; n_stops];
            self.marked_at = vec![(0, 0); n_stops];
        } else {
            self.heads.fill(NONE);
        }
        self.arena.clear();
        self.dest.trips.clear();
        self.dest.values.clear();
        for e in self.egress_at.iter_mut() {
            *e = NONE;
        }
        for m in self.marked_at.iter_mut() {
            *m = (0, 0);
        }
        self.marked_by_stop.clear();
        for (k, e) in egress.iter().enumerate() {
            let slot = &mut self.egress_at[e.stop as usize];
            // the faster leg of a stop listed twice
            if *slot == NONE || egress[*slot as usize].secs > e.secs {
                *slot = k as u32;
            }
        }
        let Probe {
            ceiling,
            departure,
            deadline,
        } = probe;
        let limit = deadline.map_or(net.cfg.max_t, |d| {
            d.saturating_sub(departure).min(net.cfg.max_t)
        });
        // Intermediate clocks use a strict cutoff. One extra second
        // admits a zero-egress arrival exactly at the deadline. The
        // original strict trip horizon can only get tighter.
        let horizon = departure.saturating_add(net.cfg.max_t);
        let ctx = Ctx {
            ceiling,
            net,
            departure,
            limit,
            horizon: deadline.map_or(horizon, |d| horizon.min(d.saturating_add(1))),
            bounds,
            group,
            walk_ties: net.cfg.walk_ties(),
        };
        if let Some((secs, walk)) = direct {
            ctx.add_arrival(
                &mut self.dest,
                Arrival {
                    total: secs,
                    fare: 0,
                    rides: 0,
                    walk,
                    label: NONE,
                    egress: NONE,
                },
            );
        }
        if !group && egress.is_empty() {
            return self.dest.trips.clone();
        }
        let mut marked: Vec<u32> = Vec::new();
        for a in access {
            let l = Label {
                time: departure.saturating_add(a.secs),
                walk: a.walk,
                fare: FareState::default(),
                rides: 0,
                stop: a.stop,
                back: NONE,
                step: Step::Access,
                next: NONE,
            };
            if let Some(id) = self.insert(&ctx, l, egress) {
                marked.push(id);
            }
        }
        let max_rides = net.cfg.max_rides;
        let mut patterns = BitSet::new(net.runs.len());
        for round in 1..=max_rides {
            if cancel.is_cancelled() || marked.is_empty() {
                break;
            }
            self.stats.rounds += 1;
            marked.retain(|&id| self.active(id));
            self.mark(&marked, &net.layer.patterns_for_stop, &mut patterns);
            let first_new = self.arena.len();
            for (i, p) in patterns.ones().enumerate() {
                if i.is_multiple_of(32) && cancel.is_cancelled() {
                    return Vec::new();
                }
                if net.runs[p].is_none() {
                    continue;
                }
                self.scan(&ctx, p as u32, round as u32, egress);
                self.scan_linked(&ctx, p as u32, round as u32, egress);
            }
            if round < max_rides {
                // Appended transfers belong to the next round. Only the
                // live rides present at this boundary can start a walk.
                marked.clear();
                marked.extend((first_new..self.arena.len()).filter_map(|i| {
                    let l = &self.arena[i];
                    (self.active(i as u32) && l.is_ride()).then_some(i as u32)
                }));
                let new_rides = marked.len();
                for i in 0..new_rides {
                    let id = marked[i];
                    if i.is_multiple_of(128) && cancel.is_cancelled() {
                        return Vec::new();
                    }
                    if !self.active(id) {
                        continue;
                    }
                    let from = self.arena[id as usize];
                    if net
                        .transfers
                        .unpriced_bounds(from.stop as usize)
                        .is_some_and(|bounds| !self.needs_transfer_row(&ctx, id, bounds))
                    {
                        continue;
                    }
                    let Some(row) = net.transfers.row(from.stop as usize) else {
                        return Vec::new();
                    };
                    for &(to, mm) in row {
                        let Some(l) = self.transfer(net, id, to, mm) else {
                            continue;
                        };
                        if let Some(t) = self.insert(&ctx, l, egress) {
                            marked.push(t);
                        }
                    }
                }
            }
        }
        self.stats.labels += self.arena.len() as u64;
        let mut out = self.dest.trips.clone();
        // the order of insertion is the order kept; sort for the caller
        out.sort_by_key(|a| (a.total, a.transfers(), a.walk, a.fare, a.label));
        out
    }

    /// Ride pattern `p` in round `round` from the marked labels at its stops.
    fn scan(&mut self, ctx: &Ctx, p: u32, round: u32, egress: &[StopLeg]) {
        let net = ctx.net;
        let pattern = &net.layer.patterns[p as usize];
        let run = net.runs[p as usize].as_ref().expect("running pattern");
        let timing = net.cfg.timing;
        if !run.fifo || (!timing.allow_estimates && !run.strict_fifo) {
            return self.scan_general(ctx, p, round, egress);
        }
        let mut riding = std::mem::take(&mut self.riding);
        riding.clear();
        for (pos, &stop) in pattern.stops.iter().enumerate() {
            if !riding.is_empty() && pattern.dropoffs[pos] && ctx.can_finish(stop, round) {
                for &r in &riding {
                    let trip = &pattern.trips[r.trip as usize];
                    if !timing.allow_estimates && !trip.published(pos, false) {
                        continue;
                    }
                    let time =
                        r.vs.saturating_add(trip.clock(pos, false, timing.equal_stops));
                    let l = Label {
                        time,
                        walk: r.walk,
                        fare: r.fare,
                        rides: r.rides,
                        stop,
                        back: r.src,
                        step: Step::Ride {
                            pattern: p,
                            trip: r.trip,
                            board_pos: r.board_pos,
                            alight_pos: pos as u32,
                            board_time: r.board_time,
                            expected: r.expected,
                        },
                        next: NONE,
                    };
                    self.insert(ctx, l, egress);
                }
            }
            if !pattern.pickups[pos] || pos + 1 == pattern.stops.len() {
                continue;
            }
            for m in self.marked_range(stop) {
                let id = self.marked_by_stop[m];
                let from = self.arena[id as usize];
                if !self.active(id) || from.rides + 1 != round {
                    continue;
                }
                // A trip-specific selector always goes through scan_general.
                let Some(earliest) = ctx.ready(&from, &self.arena, p, None) else {
                    continue;
                };
                let (trip, board_time, vs, expected) = if run.freq.is_empty() {
                    // departures never decrease from trip to trip here
                    let k = run.sched.partition_point(|&t| {
                        pattern.trips[t as usize].clock(pos, true, timing.equal_stops) <= earliest
                    });
                    let Some(&t) = run.sched.get(k) else { continue };
                    (
                        t,
                        pattern.trips[t as usize].clock(pos, true, timing.equal_stops),
                        0,
                        false,
                    )
                } else {
                    let t = run.freq[0];
                    let trip = &pattern.trips[t as usize];
                    let tt = trip.clock(pos, true, timing.equal_stops);
                    let Some((b, expected)) =
                        Boarding::new(earliest, from.time, timing.full_headway)
                            .first(&trip.frequencies, tt)
                    else {
                        continue;
                    };
                    (t, b, b.saturating_sub(tt), expected)
                };
                if !timing.allow_estimates && !pattern.trips[trip as usize].published(pos, true) {
                    continue;
                }
                let fare = match &net.fare {
                    Some(m) => m.step(&from.fare, p as i32, board_time),
                    None => from.fare,
                };
                let r = Riding {
                    src: id,
                    trip,
                    vs,
                    board_pos: pos as u32,
                    board_time,
                    expected,
                    fare,
                    walk: from.walk,
                    rides: round,
                };
                // the label it alights as cannot be within the limits
                if ctx.out_of_bounds_fare(&fare, round) {
                    continue;
                }
                let now = vs.saturating_add(pattern.trips[trip as usize].clock(
                    pos,
                    false,
                    timing.equal_stops,
                ));
                if riding.iter().any(|o| ctx.riding_dominates(o, &r, now)) {
                    continue;
                }
                riding.retain(|o| !ctx.riding_dominates(&r, o, now));
                riding.push(r);
            }
        }
        self.riding = riding;
    }

    /// Ride a pattern whose vehicles may overtake each other: each label
    /// boarding takes, for each later stop, the vehicle that gets there
    /// first.
    fn scan_general(&mut self, ctx: &Ctx, p: u32, round: u32, egress: &[StopLeg]) {
        let net = ctx.net;
        let pattern = &net.layer.patterns[p as usize];
        let run = net.runs[p as usize].as_ref().expect("running pattern");
        let freq = if net.cfg.timing.allow_estimates || run.any_exact_period {
            run.freq.as_ref()
        } else {
            &[]
        };
        if run.sched.is_empty() && freq.is_empty() {
            return;
        }
        // Collect no vehicles beyond the last feasible alighting.
        // Through trips use a separate scan, including closed platforms.
        let Some(last) = pattern
            .stops
            .iter()
            .enumerate()
            .rposition(|(j, &s)| pattern.dropoffs[j] && ctx.can_finish(s, round))
        else {
            return;
        };
        let mut cands = std::mem::take(&mut self.candidates);
        for pos in 0..last {
            if !pattern.pickups[pos] {
                continue;
            }
            let stop = pattern.stops[pos];
            for m in self.marked_range(stop) {
                let id = self.marked_by_stop[m];
                let from = self.arena[id as usize];
                if !self.active(id) || from.rides + 1 != round {
                    continue;
                }
                // A stop or route rule applies to the whole pattern.
                // Only an outgoing trip selector can change the cutoff
                // between two vehicles from this same boarding position.
                let trip_rule = from.rides > 0 && net.layer.changes.depends_on_departure(stop);
                let earliest = if trip_rule {
                    net.cfg.earliest(&from)
                } else if let Some(t) = ctx.ready(&from, &self.arena, p, None) {
                    t
                } else {
                    continue;
                };
                let end = ctx.boarding_horizon(&self.dest, stop);
                // With an expected one-second headway the half-wait is
                // zero. The threshold itself can still give a valid arrival.
                if earliest >= end {
                    continue;
                }
                let ready = |t| {
                    if trip_rule {
                        ctx.ready(&from, &self.arena, p, Some(t))
                    } else {
                        Some(earliest)
                    }
                };
                cands.clear();
                for &t in &run.sched {
                    let trip = &pattern.trips[t as usize];
                    if !net.cfg.timing.allow_estimates && !trip.published(pos, true) {
                        continue;
                    }
                    let Some(earliest) = ready(t) else {
                        continue;
                    };
                    let d = trip.clock(pos, true, net.cfg.timing.equal_stops);
                    if d > earliest && d < end {
                        cands.push((d, t, 0, false, false));
                    }
                }
                // Graph construction proves nonnegative running and dwell
                // times on the selected clocks. A normal template shift
                // then gives a lower bound at every downstream stop.
                let mut ordered = freq.is_empty() || net.graph.is_some();
                let candidates = if ordered && !freq.is_empty() {
                    run.periods.candidates(freq, earliest.max(from.time), end)
                } else {
                    freq
                };
                for &t in candidates {
                    let trip = &pattern.trips[t as usize];
                    if !net.cfg.timing.allow_estimates && !trip.published(pos, true) {
                        continue;
                    }
                    let Some(earliest) = ready(t) else {
                        continue;
                    };
                    let tt = trip.clock(pos, true, net.cfg.timing.equal_stops);
                    let boarding = Boarding::new(earliest, from.time, net.cfg.timing.full_headway);
                    for f in &trip.frequencies {
                        if !f.exact && !net.cfg.timing.allow_estimates {
                            continue;
                        }
                        if let Some(b) = boarding.at(f, tt) {
                            let offset = match b.checked_sub(tt) {
                                Some(_) if ordered && b >= end => continue,
                                Some(offset) => offset,
                                None => {
                                    ordered = false;
                                    b.saturating_sub(tt)
                                }
                            };
                            cands.push((b, t, offset, true, !f.exact));
                        }
                    }
                }
                if cands.is_empty() {
                    continue;
                }
                // ties on arrival go to the earlier departure, then to the
                // trip listed first
                cands.sort_unstable();
                for (j, &alight) in pattern.stops[..=last].iter().enumerate().skip(pos + 1) {
                    if !pattern.dropoffs[j] || !ctx.can_finish(alight, round) {
                        continue;
                    }
                    // (arrival, board time, at an expected time)
                    let label = |arrival, board_time, expected, trip| {
                        let fare = match &net.fare {
                            Some(m) => m.step(&from.fare, p as i32, board_time),
                            None => from.fare,
                        };
                        Label {
                            time: arrival,
                            walk: from.walk,
                            fare,
                            rides: round,
                            stop: alight,
                            back: id,
                            step: Step::Ride {
                                pattern: p,
                                trip,
                                board_pos: pos as u32,
                                alight_pos: j as u32,
                                board_time,
                                expected,
                            },
                            next: NONE,
                        }
                    };
                    let retain_trips = round < net.cfg.max_rides as u32
                        && net.layer.changes.depends_on_arrival(alight);
                    let mut best: Option<(i32, i32, bool, u32)> = None;
                    for &(b, t, vs, freq, expected) in &cands {
                        // Later boardings cannot beat this arrival. Ties
                        // keep the earlier boarding. When a selector needs
                        // every vehicle, best stays empty for the full scan.
                        if ordered && best.is_some_and(|(ba, ..)| b >= ba) {
                            break;
                        }
                        let trip = &pattern.trips[t as usize];
                        if !net.cfg.timing.allow_estimates && !trip.published(j, false) {
                            continue;
                        }
                        let clock = trip.clock(j, false, net.cfg.timing.equal_stops);
                        let a = if freq {
                            vs.saturating_add(clock)
                        } else {
                            clock
                        };
                        if retain_trips {
                            // A later arrival can be the only trip allowed to change.
                            self.insert(ctx, label(a, b, expected, t), egress);
                        } else if best.is_none_or(|(ba, ..)| a < ba) {
                            best = Some((a, b, expected, t));
                        }
                    }
                    let Some((arrival, board_time, expected, trip)) = best else {
                        continue;
                    };
                    let l = label(arrival, board_time, expected, trip);
                    self.insert(ctx, l, egress);
                }
            }
        }
        self.candidates = cands;
    }

    /// A lower row contains every potential target with no more than the
    /// exact cost. If none can enter the search, omit the entire exact walk.
    /// Never accept a transfer or choose a platform from this superset.
    /// Fare dominance may depend on exact arrival equality.
    fn needs_transfer_row(&self, ctx: &Ctx, id: u32, bounds: &[(u32, i32)]) -> bool {
        bounds.iter().any(|&(to, mm)| {
            self.transfer(ctx.net, id, to, mm).is_some_and(|l| {
                self.within_limits(ctx, &l) && (ctx.net.fare.is_some() || !self.dominated(ctx, &l))
            })
        })
    }

    fn transfer(&self, net: &Network, id: u32, to: u32, mm: i32) -> Option<Label> {
        let from = self.arena[id as usize];
        if mm > net.cfg.max_transfer_mm {
            return None;
        }
        let optimistic = mm / net.cfg.walk_mms;
        // Replayed station edges also refine the time when
        // street turn penalties are disabled. The table covers
        // this origin/destination pair and all its time probes.
        let street = if !self.transfer_times.is_empty() {
            self.transfer_times
                .get(&(from.stop, to))
                .copied()
                .unwrap_or(optimistic)
                .max(optimistic)
        } else {
            optimistic
        };
        let secs = net.transfer_seconds(from.stop, to, street);
        if secs > net.cfg.max_transfer_mm / net.cfg.walk_mms {
            return None;
        }
        Some(Label {
            time: from.time.saturating_add(secs),
            walk: from.walk.saturating_add(secs),
            fare: from.fare,
            rides: from.rides,
            stop: to,
            back: id,
            step: Step::Transfer,
            next: NONE,
        })
    }

    fn within_limits(&self, ctx: &Ctx, l: &Label) -> bool {
        l.time < ctx.horizon
            && !ctx.out_of_bounds_fare(&l.fare, l.rides)
            && ctx
                .ceiling
                .is_none_or(|table| table.permits(l, ctx.net.cfg.timing))
            && !ctx.pruned(&self.dest, l)
    }

    /// Put `l` in its stop's bag unless dominated or out of bounds; the
    /// labels it dominates there are dropped. A label off a vehicle at an
    /// egress stop also gives a trip to the destination.
    fn insert(&mut self, ctx: &Ctx, l: Label, egress: &[StopLeg]) -> Option<u32> {
        if !self.within_limits(ctx, &l) {
            return None;
        }
        let s = l.stop as usize;
        let id = self.admit(ctx, l)?;
        if l.is_ride() && ctx.group {
            let slot = &mut self.egress_at[s];
            if *slot == NONE || {
                let old = self.arena[*slot as usize];
                let rank = |label: Label| {
                    (
                        label.time,
                        label.rides,
                        if ctx.walk_ties { label.walk } else { 0 },
                    )
                };
                rank(l) < rank(old)
            } {
                *slot = id;
            }
        } else if l.is_ride() {
            let e = self.egress_at[s];
            if e != NONE {
                let leg = egress[e as usize];
                let fare = ctx.net.fare.as_ref().map_or(0, |m| m.total(&l.fare));
                ctx.add_arrival(
                    &mut self.dest,
                    Arrival {
                        total: l
                            .time
                            .saturating_add(leg.secs)
                            .saturating_sub(ctx.departure),
                        fare,
                        rides: l.rides,
                        walk: l.walk.saturating_add(leg.walk),
                        label: id,
                        egress: e,
                    },
                );
            }
        }
        Some(id)
    }
}

/// One search's constants.
struct Ctx<'n, 'a> {
    ceiling: Option<&'n DepartureTable>,
    net: &'n Network<'a>,
    departure: i32,
    /// Exclusive bound at intermediate stops.
    horizon: i32,
    /// Inclusive limit on door-to-door duration in this probe.
    limit: i32,
    bounds: &'n Bounds,
    group: bool,
    walk_ties: bool,
}

impl Ctx<'_, '_> {
    /// Exclusive limit for boarding a vehicle with nonnegative running
    /// and dwell times. Keep ties and the last door-to-door second, even
    /// when a final walk may finish at the strict intermediate horizon.
    fn boarding_horizon(&self, dest: &Dest, stop: u32) -> i32 {
        if self.net.graph.is_none() {
            return self.horizon;
        }
        let mut limit = self.limit;
        if self.net.cfg.time_only() {
            if let Some(first) = dest.trips.first() {
                limit = limit.min(first.total);
            }
        }
        // The boarding time already includes the passenger's margin.
        // Remove just that first charge from the path to the exit.
        let after = self
            .bounds
            .on
            .get(stop as usize)
            .map_or(0, |&[time, _, _]| {
                (time - self.net.cfg.boarding_delay_bound()).max(0)
            });
        self.horizon.min(
            self.departure
                .saturating_add(limit.saturating_sub(after))
                .saturating_add(1),
        )
    }

    /// Could an ordinary alighting reach any exit with the rides left?
    /// Through continuations are checked separately by scan_linked.
    fn can_finish(&self, stop: u32, rides: u32) -> bool {
        let Some(&[_, min, _]) = self.bounds.off.get(stop as usize) else {
            debug_assert!(self.bounds.off.is_empty());
            return self
                .ceiling
                .is_none_or(|row| row.can_alight(stop, self.departure, self.rides_left(rides)));
        };
        min != INF && i64::from(min) <= self.rides_left(rides)
    }

    fn rides_left(&self, rides: u32) -> i64 {
        self.net.cfg.max_rides as i64 - i64::from(rides)
    }

    /// No trip continuing from fare state `f` after `rides` rides can be
    /// within `max_fare`.
    fn out_of_bounds_fare(&self, f: &FareState, rides: u32) -> bool {
        match &self.net.fare {
            Some(m) if self.net.cfg.max_fare < i32::MAX => {
                m.lower_bound(f, self.rides_left(rides)) > i64::from(self.net.cfg.max_fare)
            }
            _ => false,
        }
    }

    /// Last forbidden boarding second. A transfer minimum is measured
    /// from alighting. A route's own walking and slack rules remain in force.
    fn ready(&self, from: &Label, arena: &[Label], p: u32, t: Option<u32>) -> Option<i32> {
        use crate::transit::rules::Call;
        let base = self.net.cfg.earliest(from);
        let layer = self.net.layer;
        if from.rides == 0 || !layer.changes.applies_to(from.stop) {
            return Some(base);
        }
        let (stop, arrival, pattern, trip) = from.alighted(arena)?;
        if !layer.changes.applies_from(stop) {
            return Some(base);
        }
        let a = &layer.patterns[pattern as usize];
        let b = &layer.patterns[p as usize];
        let minimum = layer.changes.minimum(
            Call {
                stop,
                route: &a.route_id,
                trip: &a.trips[trip as usize].trip_id,
            },
            Call {
                stop: from.stop,
                route: &b.route_id,
                trip: t.map_or("", |t| &b.trips[t as usize].trip_id),
            },
        );
        if minimum == i32::MAX {
            return None;
        }
        // `base` already includes the margin after walking. The published
        // interval starts at alighting. Compare the two limits without
        // counting either the walk or the margin twice.
        let timing = self.net.cfg.timing;
        let extra = if timing.slack_after_minimum {
            i32::from(timing.transfer_slack_s)
        } else {
            0
        };
        Some(base.max(arrival.saturating_add(minimum - 1).saturating_add(extra)))
    }

    /// Label dominance must preserve future transfer eligibility. Only
    /// equivalent incoming histories can dominate one another when the
    /// network declares restrictions on the next vehicle.
    fn dominates(&self, a: &Label, b: &Label, arena: &[Label]) -> bool {
        if b.is_ride() && !a.is_ride() {
            return false;
        }
        if a.time > b.time
            || a.rides > b.rides
            || self.net.cfg.earliest(a) > self.net.cfg.earliest(b)
        {
            return false;
        }
        let changes = &self.net.layer.changes;
        if changes.len() != 0 && a.rides > 0 && b.rides > 0 {
            let (s, at, p, t) = a.alighted(arena).expect("a previous ride");
            let (u, bt, q, r) = b.alighted(arena).expect("a previous ride");
            // When neither alighting stop (including its parent) has an
            // outgoing rule, all later boardings depend only on the current
            // clock and configured slack. Different walks may then merge.
            if (changes.applies_from(s) || changes.applies_from(u))
                && (s != u
                    || at > bt
                    || (changes.depends_on_route(s) && p != q)
                    || (changes.depends_on_arrival(s) && (p, t) != (q, r)))
            {
                return false;
            }
        }
        let c = &self.net.cfg.criteria;
        if (c.walk || (self.walk_ties && a.rides == b.rides)) && a.walk > b.walk {
            return false;
        }
        match &self.net.fare {
            None => true,
            Some(m) => m.dominates(
                &a.fare,
                &b.fare,
                a.time == b.time,
                b.time,
                self.horizon,
                self.rides_left(a.rides),
                self.rides_left(b.rides),
            ),
        }
    }

    /// Dominance between two travellers on the same pattern, at the stop
    /// they are reached at `now`: on the same vehicle (a frequency-based one
    /// started no later), as labels there.
    fn riding_dominates(&self, a: &Riding, b: &Riding, now: i32) -> bool {
        if a.trip != b.trip || a.vs > b.vs || a.rides > b.rides {
            return false;
        }
        let c = &self.net.cfg.criteria;
        if (c.walk || (self.walk_ties && a.rides == b.rides)) && a.walk > b.walk {
            return false;
        }
        match &self.net.fare {
            None => true,
            Some(m) => m.dominates(
                &a.fare,
                &b.fare,
                a.vs == b.vs,
                now,
                self.horizon,
                self.rides_left(a.rides),
                self.rides_left(b.rides),
            ),
        }
    }

    /// Destination objectives and the exact ranking within a tie.
    /// Apply identical rules to actual arrivals and optimistic bounds.
    fn values(&self, total: i64, rides: i64, walk: i64, fare: i64) -> ([i64; 4], [i64; 4]) {
        if self.walk_ties {
            // A direct walk has no boardings. It still beats a single
            // ride at the same time, even if the ride involves less walking.
            return (
                [total, 0, 0, 0],
                [
                    total,
                    rides,
                    walk,
                    if self.net.track_fare() { fare } else { 0 },
                ],
            );
        }
        let c = &self.net.cfg.criteria;
        let full = [
            total,
            (rides - 1).max(0),
            if c.walk { walk } else { 0 },
            if self.net.track_fare() { fare } else { 0 },
        ];
        let chosen = [
            if c.time { full[0] } else { 0 },
            if c.transfers { full[1] } else { 0 },
            full[2],
            if c.fare { full[3] } else { 0 },
        ];
        (chosen, full)
    }

    /// `a` is kept over `b` at the destination.
    fn arrival_dominates(a: ([i64; 4], [i64; 4]), b: ([i64; 4], [i64; 4])) -> bool {
        let le = (0..4).all(|k| a.0[k] <= b.0[k]);
        le && (a.0 != b.0 || a.1 <= b.1)
    }

    fn add_arrival(&self, dest: &mut Dest, a: Arrival) {
        if a.total > self.limit {
            return;
        }
        if self.net.track_fare() && a.fare > self.net.cfg.max_fare {
            return;
        }
        let va = self.values(a.total.into(), a.rides.into(), a.walk.into(), a.fare.into());
        if dest.values.iter().any(|&o| Self::arrival_dominates(o, va)) {
            return;
        }
        let mut k = 0;
        while k < dest.trips.len() {
            if Self::arrival_dominates(va, dest.values[k]) {
                dest.trips.remove(k);
                dest.values.remove(k);
            } else {
                k += 1;
            }
        }
        dest.trips.push(a);
        dest.values.push(va);
    }

    /// Lower bounds of what label `l` can become at the destination.
    /// `None` when `l` cannot reach the destination within the limits.
    fn bound(&self, l: &Label) -> Option<Bound> {
        let values = if l.is_ride() {
            &self.bounds.off
        } else {
            &self.bounds.on
        };
        debug_assert!(values.is_empty() || (l.stop as usize) < values.len());
        let b = values.get(l.stop as usize).copied().unwrap_or([0; 3]);
        if b.contains(&INF) {
            return None;
        }
        let total = i64::from(l.time) + i64::from(b[0]) - i64::from(self.departure);
        let rides = i64::from(l.rides) + i64::from(b[1]);
        if total > i64::from(self.limit) || rides > self.net.cfg.max_rides as i64 {
            return None;
        }
        let fare = match &self.net.fare {
            Some(m) => m.lower_bound(&l.fare, self.rides_left(l.rides)),
            None => 0,
        };
        Some(Bound {
            total,
            rides,
            walk: i64::from(l.walk) + i64::from(b[2]),
            fare,
        })
    }

    /// A trip found to the destination is better than anything `l` can
    /// become.
    fn pruned(&self, dest: &Dest, l: &Label) -> bool {
        let Some(b) = self.bound(l) else {
            return true;
        };
        if dest.trips.is_empty() {
            return false;
        }
        let (chosen, full) = self.values(b.total, b.rides, b.walk, b.fare);
        if self.walk_ties {
            // Every component is a lower bound. Once a winner beats the
            // boarding count, a shorter walk cannot rescue the label.
            return dest.values.iter().any(|&(_, rank)| rank <= full);
        }
        dest.values.iter().any(|&(dc, df)| {
            (0..4).all(|k| dc[k] <= chosen[k]) && (dc != chosen || (0..4).all(|k| df[k] <= full[k]))
        })
    }
}
