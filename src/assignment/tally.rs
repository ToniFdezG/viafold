//! Accumulate weighted movements directly from the selected ride labels.
use super::{flow::Flow, *};
use crate::calendar::View;
use crate::kernel::{
    ExpectedTime, FrequencyRide, JourneyOutcome, JourneyRide, JourneyTime, JourneyTrace, Vehicle,
};

mod report;

type Stop<'a> = (&'a str, &'a str);
type Line<'a> = (&'a str, &'a str, Option<u8>);
type Run = (u32, Option<i32>);

// Bound distinct intervals across all groups, including the optional
// breakdown. No more than two endpoints per interval in a final sweep.
const MAX_INTERVALS: usize = 262_144;
const MAX_RIDES: usize = 1_000_000;

struct Movement {
    pattern: u32,
    trip: u32,
    board_pos: u32,
    alight_pos: u32,
    passengers: f64,
    seconds: f64,
    first: bool,
    stay_seated: bool,
    alights: bool,
}

struct Pattern {
    sample_trip: u32,
    flow: Flow,
    runs: BTreeMap<Run, Flow>,
}

#[derive(Default)]
struct LineTotal<'a> {
    crowding: Crowding,
    boardings: f64,
    continuations: f64,
    travel_s: f64,
    metres: Option<f64>,
    peak: Option<SegmentLoad<'a>>,
}

pub(super) struct Tally<'a> {
    network: &'a View<'a>,
    date: u32,
    equal_stops: bool,
    by_trip: bool,
    track_runs: bool,
    intervals: usize,
    rides: usize,
    patterns: BTreeMap<(u32, Option<u8>), Pattern>,
    stops: BTreeMap<Stop<'a>, StopLoad<'a>>,
    lines: BTreeMap<Line<'a>, LineTotal<'a>>,
    summary: AssignmentSummary,
}

fn stop(id: &str) -> Result<Stop<'_>, String> {
    id.split_once(':')
        .filter(|(feed, id)| !feed.is_empty() && !id.is_empty())
        .ok_or_else(|| "invalid feed or platform key".into())
}

fn get_trip<'a>(view: &'a View<'_>, pattern: u32, trip: u32) -> Result<Vehicle<'a>, String> {
    view.transit()
        .and_then(|layer| layer.vehicle_at(pattern, trip))
        .ok_or_else(|| "missing assignment vehicle".into())
}

fn call<'a>(v: &Vehicle<'a>, pos: u32, equal: bool) -> Result<crate::kernel::Call<'a>, String> {
    v.call(pos, equal)
        .ok_or_else(|| "invalid assignment stop position".into())
}

fn add(slot: &mut f64, x: f64) -> Result<(), String> {
    *slot += x;
    if slot.is_finite() {
        Ok(())
    } else {
        Err("passenger totals exceed numeric limits".into())
    }
}

impl<'a> Tally<'a> {
    pub(super) fn new(view: &'a View<'a>, date: u32, equal_stops: bool) -> Self {
        Self {
            network: view,
            date,
            equal_stops,
            by_trip: false,
            track_runs: false,
            intervals: 0,
            rides: 0,
            patterns: BTreeMap::new(),
            stops: BTreeMap::new(),
            lines: BTreeMap::new(),
            summary: AssignmentSummary {
                passenger_km: Some(0.),
                ..Default::default()
            },
        }
    }

    pub(super) fn timetable(view: &'a View<'a>, q: &AssignmentRequest, equal_stops: bool) -> Self {
        let mut tally = Self::new(view, q.query.date, equal_stops);
        tally.by_trip = q.by_trip;
        tally.track_runs = q.by_trip || q.capacity.is_some();
        tally.summary.crowding = q.capacity.as_ref().map(|_| Crowding::default());
        tally
    }

    /// The same accounting applies to actual boarding counts and
    /// expectations over several possible boarding strategies.
    fn account(&mut self, weight: f64, boardings: f64, estimated: bool) -> Result<(), String> {
        let totals = &mut self.summary;
        if estimated {
            add(&mut totals.estimated, weight)?;
        }
        if boardings == 0. {
            add(&mut totals.direct, weight)?;
        } else {
            add(&mut totals.transit, weight)?;
            add(&mut totals.boardings, weight * boardings)?;
            add(&mut totals.transfers, weight * (boardings - 1.))?;
        }
        Ok(())
    }

    pub(super) fn expected(
        &mut self,
        weight: f64,
        time: Option<ExpectedTime>,
    ) -> Result<(), String> {
        add(&mut self.summary.requested, weight)?;
        let Some(t) = time else {
            return add(&mut self.summary.unreachable, weight);
        };
        self.account(weight, t.boardings, t.boardings > 0.)?;
        add(
            &mut self.summary.passenger_hours,
            weight * t.riding_s / 3600.,
        )
    }

    pub(super) fn pooled(&mut self, r: &FrequencyRide) -> Result<(), String> {
        self.rides += 1;
        if self.rides > MAX_RIDES {
            return Err("assignment exceeds ride limit".into());
        }
        self.interval(
            Movement {
                pattern: r.pattern,
                trip: r.sample_trip,
                board_pos: r.board_pos,
                alight_pos: r.alight_pos,
                passengers: r.passengers,
                seconds: r.riding_s,
                first: r.first,
                stay_seated: r.stay_seated,
                alights: r.alights,
            },
            None,
        )
    }

    pub(super) fn record(
        &mut self,
        index: usize,
        weight: f64,
        trace: &JourneyTrace,
    ) -> Result<PairLoad, String> {
        let mut pair = PairLoad {
            index,
            passengers: weight,
            journey: trace.outcome.into(),
            riding_s: None,
            waiting_s: None,
        };
        let totals = &mut self.summary;
        add(&mut totals.requested, weight)?;
        match trace.outcome {
            JourneyOutcome::Unreachable => add(&mut totals.unreachable, weight)?,
            JourneyOutcome::EstimatesRequired => add(&mut totals.estimates_required, weight)?,
            JourneyOutcome::Found(time) => {
                self.account(weight, f64::from(time.boardings), time.estimated)?;
                let riding = self.load(time, &trace.rides, weight)?;
                let waiting = time.arrival_s - time.departure_s - time.walking_s - riding;
                pair.riding_s = Some(riding as u32);
                pair.waiting_s =
                    Some(u32::try_from(waiting).map_err(|_| "negative assignment wait")?);
                add(
                    &mut self.summary.passenger_hours,
                    weight * f64::from(riding) / 3600.,
                )?;
            }
        }
        Ok(pair)
    }

    fn load(
        &mut self,
        time: JourneyTime,
        rides: &[JourneyRide],
        weight: f64,
    ) -> Result<i32, String> {
        self.rides += rides.len();
        if self.rides > MAX_RIDES {
            return Err("assignment exceeds ride limit".into());
        }
        let mut cursor = time.departure_s;
        let mut riding = 0;
        let mut boardings = 0;
        for (i, r) in rides.iter().enumerate() {
            if r.board_s < cursor
                || r.alight_s < r.board_s
                || r.alight_s > time.arrival_s
                || (r.stay_seated && i == 0)
                || r.board_pos >= r.alight_pos
            {
                return Err("invalid assignment ride or clock".into());
            }
            let duration = r.alight_s - if r.stay_seated { cursor } else { r.board_s };
            self.interval(
                Movement {
                    pattern: r.pattern,
                    trip: r.trip,
                    board_pos: r.board_pos,
                    alight_pos: r.alight_pos,
                    passengers: weight,
                    seconds: f64::from(duration),
                    first: boardings == 0,
                    stay_seated: r.stay_seated,
                    alights: !rides.get(i + 1).is_some_and(|next| next.stay_seated),
                },
                self.track_runs.then_some(r),
            )?;
            riding += duration;
            cursor = r.alight_s;
            if !r.stay_seated {
                boardings += 1;
            }
        }
        if boardings != time.boardings {
            return Err("inconsistent assignment boarding count".into());
        }
        Ok(riding)
    }

    /// Both models charge the same ordered stop interval. Only a
    /// timetable event can identify a run or a headway template.
    fn interval(&mut self, r: Movement, event: Option<&JourneyRide>) -> Result<(), String> {
        let weight = r.passengers;
        let v = get_trip(self.network, r.pattern, r.trip)?;
        let board = call(&v, r.board_pos, self.equal_stops)?;
        let (feed, from) = stop(board.stop)?;
        let (end_feed, to) = stop(call(&v, r.alight_pos, self.equal_stops)?.stop)?;
        if feed != end_feed {
            return Err("ride crosses feeds".into());
        }
        let line = self
            .lines
            .entry((feed, v.route(), v.direction()))
            .or_insert_with(|| LineTotal {
                metres: Some(0.),
                ..Default::default()
            });
        add(&mut line.travel_s, weight * r.seconds)?;
        if r.stay_seated {
            add(&mut line.continuations, weight)?;
        } else {
            add(&mut line.boardings, weight)?;
            let at = self.stops.entry((feed, from)).or_insert_with(|| StopLoad {
                feed,
                stop: from,
                ..Default::default()
            });
            add(&mut at.boardings, weight)?;
            if r.first {
                add(&mut at.first_boardings, weight)?;
            } else {
                add(&mut at.transfers_in, weight)?;
            }
        }
        if r.alights {
            let at = self.stops.entry((feed, to)).or_insert_with(|| StopLoad {
                feed,
                stop: to,
                ..Default::default()
            });
            add(&mut at.alightings, weight)?;
        }

        let p = self
            .patterns
            .entry((r.pattern, v.direction()))
            .or_insert_with(|| Pattern {
                sample_trip: r.trip,
                flow: Flow::default(),
                runs: BTreeMap::new(),
            });
        self.intervals += usize::from(p.flow.add(r.board_pos, r.alight_pos, weight));
        if let Some(r) = event {
            let start = if r.expected {
                None
            } else {
                let (_, offset) = self.network.source(self.date, r.pattern);
                let first = call(&v, 0, self.equal_stops)?.departure_s;
                let shift = i64::from(r.board_s) - i64::from(board.departure_s);
                Some(
                    i32::try_from(i64::from(first) + shift - i64::from(offset))
                        .map_err(|_| "invalid assignment departure")?,
                )
            };
            let flow = p.runs.entry((r.trip, start)).or_default();
            self.intervals += usize::from(flow.add(r.board_pos, r.alight_pos, weight));
        }
        if self.intervals > MAX_INTERVALS {
            return Err("assignment exceeds interval limit".into());
        }
        Ok(())
    }
}
