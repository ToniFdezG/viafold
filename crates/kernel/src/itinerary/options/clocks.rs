//! Clocks and optional ride labels from the detailed search. One set of street searches
//! and reverse lower bounds serves every clock requested for the pair.
mod batch;
mod grid;
pub(super) use grid::Recent;
mod hints;
mod targets;
mod traces;
pub use traces::{journey_series, journey_traces, JourneyRide, JourneyTrace};

use super::{dispatch, JourneyScan, Point, Shared, Split, StopPaths, ViaOrders, Worker};
use crate::options::bounds::Bounds;
use crate::options::search::{Arrival, Correction, DepartureTable, Search, Step, StopLeg, NONE};
use crate::street::link::find_split;
use crate::street::p2p::WalkArea;
use crate::{Criterion, Mode, Network, RouteError, TransitLayer, TripOptionsParams};
use std::borrow::Cow;
use std::collections::HashMap;

trait Capture: Sized {
    fn empty(outcome: JourneyOutcome) -> Self;
    fn selected(time: JourneyTime, search: &Search, arrival: Arrival) -> Self;
}

impl Capture for JourneyOutcome {
    fn empty(outcome: JourneyOutcome) -> Self {
        outcome
    }
    fn selected(time: JourneyTime, _: &Search, _: Arrival) -> Self {
        Self::Found(time)
    }
}

/// One closed interval of service seconds on a single query clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JourneyWindow {
    /// Earliest departure, fixed unless searching by arrival.
    pub start_s: i32,
    /// Latest permitted arrival including egress.
    pub deadline_s: i32,
    /// Select the latest feasible departure in the interval.
    pub arrive_by: bool,
}

/// Times and provenance of a fastest trip without its geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JourneyTime {
    /// Actual selected departure on the query clock.
    pub departure_s: i32,
    /// Arrival including the final street leg.
    pub arrival_s: i32,
    /// Number of boardings, including the first. Zero for a direct trip.
    pub boardings: u32,
    /// Total seconds on foot under the same policy as trip options.
    pub walking_s: i32,
    /// At least one selected event requires accepting estimates.
    pub estimated: bool,
}

/// A strict miss can be explained without returning a relaxed clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JourneyOutcome {
    /// A feasible trip under the requested event policy.
    Found(JourneyTime),
    /// No feasible trip, even when allowing estimates.
    Unreachable,
    /// Rejected by the event policy. No times are returned.
    EstimatesRequired,
}

/// Door-to-door seconds and event policy outcome for a single window.
/// A missing result never carries a duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JourneyDuration {
    /// A feasible trip, including any waiting before the actual arrival.
    Found {
        /// Whole seconds between selected departure and arrival.
        duration_s: u32,
        /// At least one selected event requires accepting estimates.
        estimated: bool,
    },
    /// No feasible result even with estimates.
    Unreachable,
    /// Only a search allowing estimated events found a result.
    EstimatesRequired,
}

impl Capture for JourneyDuration {
    fn empty(outcome: JourneyOutcome) -> Self {
        match outcome {
            JourneyOutcome::Found(time) => Self::found(time),
            JourneyOutcome::Unreachable => Self::Unreachable,
            JourneyOutcome::EstimatesRequired => Self::EstimatesRequired,
        }
    }

    fn selected(time: JourneyTime, _: &Search, _: Arrival) -> Self {
        Self::found(time)
    }
}

impl JourneyDuration {
    fn found(time: JourneyTime) -> Self {
        Self::Found {
            duration_s: (time.arrival_s - time.departure_s) as u32,
            estimated: time.estimated,
        }
    }
}

/// Like [journey_times], with the same order, validation, search and
/// cancellation. Retain only elapsed seconds and event policy outcomes.
/// For deadlines exclude any time remaining after actual arrival.
pub fn journey_durations(
    network: &Network,
    origins: &[Point],
    destinations: &[Point],
    windows: &[JourneyWindow],
    params: &TripOptionsParams,
) -> Result<Vec<Vec<JourneyDuration>>, RouteError> {
    dispatch_clocks(
        network,
        origins,
        destinations,
        batch::Windows::Shared(windows),
        params,
        std::convert::identity,
    )
}

/// Query ordered pairs of (latitude, longitude) at multiple service clocks.
/// Output is pair-major then window-major. A strict miss is checked with
/// estimates allowed for that cell alone. Like a detailed journey, this uses
/// a deterministic expected wait for unscheduled frequencies when allowed.
///
/// Only the time objective is used. Windows replace the ordinary departure,
/// deadline and minute grid. Each must fit the trip budget and the 48-hour
/// axis. Returns an error for inconsistent dimensions, invalid parameters,
/// fares or cancellation. The caller bounds the number of pairs per batch.
pub fn journey_times(
    network: &Network,
    origins: &[Point],
    destinations: &[Point],
    windows: &[JourneyWindow],
    params: &TripOptionsParams,
) -> Result<Vec<Vec<JourneyOutcome>>, RouteError> {
    dispatch_clocks(
        network,
        origins,
        destinations,
        batch::Windows::Shared(windows),
        params,
        std::convert::identity,
    )
}

fn dispatch_clocks<T: Capture + Send, R: Send>(
    network: &Network,
    origins: &[Point],
    destinations: &[Point],
    schedule: batch::Windows<'_>,
    params: &TripOptionsParams,
    finish: impl Fn(Vec<T>) -> R + Sync,
) -> Result<Vec<R>, RouteError> {
    params.require_fixed_clocks()?;
    let windows = schedule.all();
    if windows.is_empty()
        || windows.iter().any(|w| {
            w.start_s < 0
                || w.deadline_s >= 48 * 3600
                || w.deadline_s < w.start_s
                || w.deadline_s - w.start_s > params.max_trip_duration.saturating_mul(60)
        })
    {
        return Err(RouteError::Invalid("invalid journey time windows".into()));
    }
    if params.fare_structure.is_some() || params.max_fare.is_finite() {
        return Err(RouteError::Invalid(
            "journey times do not support fare constraints".into(),
        ));
    }
    network.check_stair_time_factor(params.timing.stairs_time_factor)?;
    let mut p = params.clone();
    p.criteria = vec![Criterion::Time];
    p.time_resolution = 1;
    p.walk_resolution = 1;
    p.time_window = 1;
    p.departure_time = windows[0].start_s;
    p.arrive_by_s = None;
    p.itineraries = false;
    let tuned = if p.transit_modes.is_empty() {
        None
    } else {
        network.at_pathway_speed(p.walk_speed, p.timing.pathway_timing, &p.cancel)?
    };
    dispatch(
        network.street(),
        network.tuned_pair(&tuned),
        super::Work::Pairs(origins.len(), destinations.len()),
        &p,
        &network.option_cache,
        |sh| batch::run(sh, origins, destinations, schedule, finish),
    )
}

type Key = (u64, u64);
fn key(point: Point) -> Key {
    (point.0.to_bits(), point.1.to_bits())
}

#[derive(Clone)]
struct Origin {
    legs: Box<[StopLeg]>,
    area: Option<WalkArea>,
}

struct Destination {
    key: Key,
    split: Option<Split>,
    legs: std::sync::Arc<[StopLeg]>,
    bounds: Bounds,
    hints: hints::Rows,
}

/// Keep only stop clocks, never full street search trees. The caller
/// orders work by destination, so one set of bounds usually suffices.
/// Exact input bits prevent reusing results across nearby projections.
#[derive(Default)]
pub(super) struct Endpoints {
    access: HashMap<Key, Origin>,
    bytes: usize,
    last: Option<Destination>,
    exits: targets::Exits,
    transfers: targets::TransferWalks,
    targets: Option<targets::Targets>,
}

const MAX_ORIGINS: usize = 1024;
const MAX_LEG_BYTES: usize = 512 * 1024;

impl Endpoints {
    fn retain_origin(&mut self, key: Key, origin: Origin) {
        let bytes = std::mem::size_of_val(&*origin.legs);
        if self.access.len() < MAX_ORIGINS && bytes <= MAX_LEG_BYTES - self.bytes {
            self.access.insert(key, origin);
            self.bytes += bytes;
        }
    }
}

fn street_times<T: Capture>(windows: &[JourneyWindow], direct: Option<(i32, i32)>) -> Vec<T> {
    windows
        .iter()
        .map(|w| {
            let (duration, walking_s) = direct?;
            let departure_s = if w.arrive_by {
                w.deadline_s - duration
            } else {
                w.start_s
            };
            let arrival_s = departure_s + duration;
            (departure_s >= w.start_s && arrival_s <= w.deadline_s).then_some(JourneyTime {
                departure_s,
                arrival_s,
                walking_s,
                boardings: 0,
                estimated: false,
            })
        })
        .map(|t| T::empty(t.map_or(JourneyOutcome::Unreachable, JourneyOutcome::Found)))
        .collect()
}

fn clocks<T: Capture>(
    sh: &Shared,
    (o, d): (Point, Point),
    windows: &[JourneyWindow],
    single_pair: bool,
    worker: &mut Worker,
    initial: &[Correction],
    grid: Option<&grid::Grid>,
) -> Result<Vec<T>, RouteError> {
    let Worker {
        splits: scratch,
        search,
        endpoints,
    } = worker;
    if ![o.0, o.1, d.0, d.1].iter().all(|v| v.is_finite()) {
        return Err(RouteError::Invalid("invalid journey endpoint".into()));
    }
    if o == d {
        let linked = grid.map_or_else(
            || find_split(sh.net, o.0, o.1, sh.p.mode, scratch).is_some(),
            |g| g.exit(d).split.is_some(),
        );
        return Ok(street_times(windows, linked.then_some((0, 0))));
    }
    let mut via = ViaOrders::as_stated();
    let limit = sh.ip.direct_limit_s(sh.p.timing.direct_walk_s);
    let direct = |scratch: &mut Vec<u32>, via: &mut ViaOrders| {
        super::super::direct_path(sh.net, sh.ip, o, d, scratch, via, limit)
            .map(|path| path.duration)
            .filter(|&t| t <= limit)
            .map(|t| (t, if sh.p.mode == Mode::Walk { t } else { 0 }))
    };
    let (Some(planner), Some(sn)) = (&sh.planner, &sh.search_net) else {
        return Ok(street_times(windows, direct(scratch, &mut via)));
    };
    // A window on one pair can share the detailed route's bounded
    // path cache with its later reconstruction. A matrix already has
    // endpoint storage and must not evict these paths with each cell.
    let walks = if single_pair { sh.walks } else { None };
    let paths = StopPaths::from_planner(planner, sn, walks);
    let origin = match grid
        .map(|g| g.access(o))
        .or_else(|| endpoints.access.get(&key(o)))
    {
        Some(stored) => Cow::Borrowed(stored),
        None => {
            let (walk, legs) = paths.access(o, scratch, &mut via);
            Cow::Owned(Origin {
                legs: legs.into_boxed_slice(),
                area: WalkArea::from_access(&walk.street, limit),
            })
        }
    };
    sh.p.cancel.check()?;
    let possible = origin.area.is_none_or(|area| {
        let split = endpoints
            .last
            .as_ref()
            .filter(|last| last.key == key(d) && sh.ip.egress_mode == Mode::Walk)
            .map(|last| last.split)
            .unwrap_or_else(|| find_split(sh.net, d.0, d.1, Mode::Walk, scratch));
        split.is_some_and(|ds| area.possible(sh.net, &ds))
    });
    let direct = if let Some(grid) = grid {
        grid.direct(o, d).map(|t| (t, t))
    } else if possible {
        direct(scratch, &mut via)
    } else {
        None
    };
    let access = &origin.legs;
    let out = if access.is_empty() {
        street_times(windows, direct)
    } else {
        let repeated = endpoints
            .last
            .as_ref()
            .is_some_and(|last| last.key == key(d));
        if !repeated {
            // Release old bounds before allocating the next reverse search.
            endpoints.last.take();
            endpoints.targets.take();
            let (split, legs, replayed) = if let Some(grid) = grid {
                let col = grid.exit(d);
                (col.split, col.legs.clone(), false)
            } else {
                let (exit, split, legs) = paths.egress(d, scratch, &mut via)?;
                (split, legs.into(), exit.street.replayed())
            };
            let reverse_pair =
                single_pair && sn.graph.is_some() && windows.iter().all(|w| w.arrive_by);
            let bounds = if reverse_pair || (grid.is_some() && hints::Rows::covers(sn, windows)) {
                // All pairs for this destination can use the stronger
                // timetable clocks. The unbounded fallback is exact too.
                Bounds::without_rows()
            } else {
                Bounds::for_pair(sn, &legs, replayed)
            };
            endpoints.last = Some(Destination {
                key: key(d),
                split,
                legs,
                bounds,
                hints: hints::Rows::default(),
            });
        }
        let dest = endpoints.last.as_mut().expect("destination prepared");
        if dest.legs.is_empty() {
            street_times(windows, direct)
        } else {
            search.transfer_times.clear();
            search.transfer_times.extend(initial.iter().copied());
            JourneyScan {
                walks,
                traces: None,
                planner,
                sn,
                access,
                egress: &dest.legs,
                direct,
                bounds: &dest.bounds,
            }
            .clocks(
                search,
                windows,
                &sh.p.cancel,
                (repeated || grid.is_some()).then_some(&mut dest.hints),
            )?
        }
    };
    if let Cow::Owned(entry) = origin {
        endpoints.retain_origin(key(o), entry);
    }
    Ok(out)
}

impl JourneyScan<'_> {
    fn clocks<T: Capture>(
        &mut self,
        search: &mut Search,
        windows: &[JourneyWindow],
        cancel: &crate::CancelToken,
        mut hints: Option<&mut hints::Rows>,
    ) -> Result<Vec<T>, RouteError> {
        let relaxed = self.sn.with_estimates();
        let mut fallback = relaxed.as_ref().map(|sn| JourneyScan {
            sn,
            traces: None,
            ..*self
        });
        let mut out = Vec::with_capacity(windows.len());
        for w in windows {
            cancel.check()?;
            let result =
                if let Some((_, answer)) = self.query::<T>(search, w, hints.as_deref_mut())? {
                    answer
                } else if let Some(scan) = &mut fallback {
                    if scan
                        .query::<JourneyOutcome>(search, w, hints.as_deref_mut())?
                        .is_some()
                    {
                        T::empty(JourneyOutcome::EstimatesRequired)
                    } else {
                        T::empty(JourneyOutcome::Unreachable)
                    }
                } else {
                    T::empty(JourneyOutcome::Unreachable)
                };
            out.push(result);
        }
        Ok(out)
    }

    /// The arrival labels refer to the current search arena. Reuse
    /// them only when the last probe was the winning departure.
    pub(super) fn latest(
        &mut self,
        search: &mut Search,
        start_s: i32,
        deadline_s: i32,
        ceiling: Option<&DepartureTable>,
    ) -> Result<Option<(i32, Vec<Arrival>)>, RouteError> {
        let w = JourneyWindow {
            start_s,
            deadline_s,
            arrive_by: true,
        };
        let hint = self.prediction(&w, ceiling);
        let mut last = None;
        let result = crate::options::deadline::latest(
            start_s,
            deadline_s,
            hint,
            |dep| {
                let found = self.arrivals(search, dep, Some(deadline_s), ceiling)?;
                let best = found.iter().map(|a| a.total).min();
                last = Some((dep, found));
                Ok(best
                    .filter(|&t| t <= deadline_s - dep)
                    .map(|t| (dep, dep + t)))
            },
            |a| a.1,
        )?;
        let Some((departure, _)) = result else {
            return Ok(None);
        };
        if let Some((_, arrivals)) = last.filter(|(d, _)| *d == departure) {
            return Ok(Some((departure, arrivals)));
        }
        let arrivals = self.arrivals(search, departure, Some(deadline_s), ceiling)?;
        Ok(Some((departure, arrivals)))
    }

    fn query<T: Capture>(
        &mut self,
        search: &mut Search,
        w: &JourneyWindow,
        hints: Option<&mut hints::Rows>,
    ) -> Result<Option<(JourneyTime, T)>, RouteError> {
        if !w.arrive_by {
            return self.fastest(search, w.start_s, w.deadline_s, None);
        }
        let table;
        let (hint, ceiling) = match hints {
            Some(rows) => rows.predict(self, w)?,
            None if self.bounds.off.is_empty() => {
                // A single pair needs one live row at a time, regardless
                // of how many deadlines are requested.
                table = self.sn.departure_table(
                    self.egress,
                    w.start_s,
                    w.deadline_s,
                    &self.planner.p.cancel,
                )?;
                (self.prediction(w, table.as_ref()), table.as_ref())
            }
            None => (self.single_hint(w)?, None),
        };
        crate::options::deadline::latest(
            w.start_s,
            w.deadline_s,
            hint,
            |dep| self.fastest(search, dep, w.deadline_s, ceiling),
            |(trip, _)| trip.arrival_s,
        )
    }

    fn prediction(&self, w: &JourneyWindow, table: Option<&DepartureTable>) -> Option<i32> {
        table.and_then(|row| {
            row.hint(
                self.access,
                self.direct.map(|d| d.0),
                w.start_s,
                w.deadline_s,
                self.sn.cfg.timing.board_slack_s,
            )
        })
    }

    fn fastest<T: Capture>(
        &mut self,
        search: &mut Search,
        dep: i32,
        deadline: i32,
        ceiling: Option<&DepartureTable>,
    ) -> Result<Option<(JourneyTime, T)>, RouteError> {
        let found = self
            .arrivals(search, dep, Some(deadline), ceiling)?
            .into_iter()
            .min_by_key(|a| a.total);
        Ok(found.filter(|a| a.total <= deadline - dep).map(|a| {
            let time = journey_time(self.sn.layer, search, dep, a);
            (time, T::selected(time, search, a))
        }))
    }
}

fn journey_time(layer: &TransitLayer, search: &Search, dep: i32, a: Arrival) -> JourneyTime {
    JourneyTime {
        departure_s: dep,
        arrival_s: dep + a.total,
        walking_s: a.walk,
        boardings: a.rides,
        estimated: estimated(layer, search, a),
    }
}

/// Read the selected vehicles and exact stop positions before the next
/// timetable probe reuses the label arena.
fn estimated(layer: &TransitLayer, search: &Search, arrival: Arrival) -> bool {
    let mut i = arrival.label;
    while i != NONE {
        let l = search.arena[i as usize];
        if let Step::Ride {
            pattern,
            trip,
            board_pos,
            alight_pos,
            expected,
            ..
        } = l.step
        {
            let vehicle = &layer.patterns[pattern as usize].trips[trip as usize];
            if expected
                || vehicle.trip_id.is_empty()
                || !vehicle.published(board_pos as usize, true)
                || !vehicle.published(alight_pos as usize, false)
            {
                return true;
            }
        }
        i = l.back;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_large_origins_and_keep_only_the_first_bounded_set() {
        let mut endpoints = Endpoints::default();
        let leg = StopLeg {
            stop: 42,
            walk: 17,
            secs: 17,
        };
        let entry = |count| Origin {
            legs: vec![leg; count].into_boxed_slice(),
            area: None,
        };
        let n = MAX_LEG_BYTES / size_of::<StopLeg>();
        endpoints.retain_origin((1, 2), entry(n + 1));
        assert!(endpoints.access.is_empty());
        endpoints.retain_origin((1, 2), entry(n));
        endpoints.retain_origin((3, 4), entry(1));
        assert_eq!(endpoints.access.len(), 1);
        assert!(endpoints.bytes <= MAX_LEG_BYTES);
        for i in 0..MAX_ORIGINS {
            endpoints.retain_origin((5, i as u64), entry(0));
        }
        assert_eq!(endpoints.access.len(), MAX_ORIGINS);
        assert_eq!(endpoints.access[&(1, 2)].legs.len(), n);
        assert!(!endpoints.access.contains_key(&(5, MAX_ORIGINS as u64 - 1)));
    }
}
