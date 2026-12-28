//! Stop-level events and service periods without a second timetable index.
use crate::{CancelToken, Engine, Interpolation, Period, checkpoint, model::EventEvidence};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use viafold_kernel::{Call, RouteError, Vehicle};

/// Which passenger event to inspect at a stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopEvent {
    /// An allowed pickup with at least one later stop.
    #[default]
    Departure,
    /// An allowed drop-off with at least one earlier stop.
    Arrival,
}

fn default_results() -> usize {
    50
}

/// Inspect a half-open interval of service seconds on a named GTFS stop.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopBoardRequest {
    /// Agency-local anchor date as YYYYMMDD.
    pub date: u32,
    /// GTFS namespace.
    pub feed: String,
    /// Local GTFS stop ID. Further colons are part of the ID.
    pub stop: String,
    /// Inclusive start, 0 to 172799 seconds.
    pub start_s: u32,
    /// Exclusive end, up to 172800 seconds.
    pub end_s: u32,
    #[serde(default)]
    pub event: StopEvent,
    /// Include service on adjacent dates on the same elapsed clock.
    #[serde(default)]
    pub adjacent_days: bool,
    /// Include inferred times, conditional or predicted calls and non-exact periods.
    #[serde(default)]
    pub allow_estimates: bool,
    #[serde(default)]
    pub interpolation: Interpolation,
    /// Maximum returned rows, 1..=4096. Defaults to 50.
    #[serde(default = "default_results")]
    pub max_results: usize,
}

/// One service event, or one overlapping non-exact frequency interval.
/// Time fields use the anchor date, even for adjacent-day vehicles.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct BoardEntry<'a> {
    /// A concrete clock for scheduled or exact frequency service.
    /// Always null when the operator specifies only a headway.
    pub time_s: Option<i32>,
    /// Complete service interval at this stop before clipping to the query.
    /// Null for an ordinary scheduled departure or arrival.
    pub period: Option<Period>,
    /// Original service date and its origin on the query time axis.
    pub service_date: u32,
    pub service_offset_s: i32,
    /// Feed-local trip or frequency template.
    pub trip: &'a str,
    pub route: &'a str,
    pub route_type: i32,
    pub short_name: Option<&'a str>,
    pub long_name: Option<&'a str>,
    pub headsign: Option<&'a str>,
    pub wheelchair_accessible: Option<bool>,
    /// Original stop_sequence. Loops can yield multiple calls.
    pub stop_sequence: u32,
    /// True for any source limitation, prediction or headway-only row.
    pub estimated: bool,
    pub evidence: EventEvidence,
}

/// Earliest events or overlapping headway intervals, plus full counts.
#[derive(Debug, Serialize)]
pub struct StopBoard<'a> {
    pub date: u32,
    pub feed: &'a str,
    pub stop: &'a str,
    pub name: Option<&'a str>,
    pub wheelchair_boarding: Option<bool>,
    pub event: StopEvent,
    /// Number of eligible entries before pagination.
    pub matched: u64,
    /// Entries dropped by the strict timing rule, including headway periods.
    pub excluded_estimates: u64,
    pub truncated: bool,
    pub entries: Vec<BoardEntry<'a>>,
}

/// The time key of an interval is its first second inside this request.
struct Ranked<'a> {
    key: (i32, &'a str, &'a str, u32, u32, usize),
    entry: BoardEntry<'a>,
}
impl Ord for Ranked<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key.cmp(&other.key)
    }
}
impl PartialOrd for Ranked<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Ranked<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for Ranked<'_> {}

struct Pending<'a> {
    matched: u64,
    excluded: u64,
    heap: BinaryHeap<Ranked<'a>>,
}

fn invalid(reason: &str) -> RouteError {
    RouteError::Invalid(reason.into())
}

impl<'a> Pending<'a> {
    /// Each sequence is sorted. Once one event cannot enter a full
    /// heap, no later event in that sequence can displace an earlier one.
    fn keep(&mut self, limit: usize, at: i32, entry: BoardEntry<'a>, period: usize) -> bool {
        let item = Ranked {
            key: (
                at,
                entry.route,
                entry.trip,
                entry.stop_sequence,
                entry.service_date,
                period,
            ),
            entry,
        };
        if self.heap.len() < limit {
            self.heap.push(item);
        } else if let Some(mut worst) = self.heap.peek_mut() {
            if item >= *worst {
                return false;
            }
            *worst = item;
        }
        true
    }

    fn count(&mut self, n: u64, exclude: bool) -> Result<bool, RouteError> {
        let total = if exclude {
            &mut self.excluded
        } else {
            &mut self.matched
        };
        *total = total
            .checked_add(n)
            .ok_or_else(|| invalid("too many stop events"))?;
        Ok(!exclude)
    }

    fn consider(
        &mut self,
        q: &StopBoardRequest,
        day: (u32, i32),
        vehicle: Vehicle<'a>,
        call: Call<'a>,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        let (source, time) = match q.event {
            StopEvent::Departure => (call.board, call.departure_s),
            StopEvent::Arrival => (call.alight, call.arrival_s),
        };
        let (short_name, long_name) = vehicle.route_names();
        let entry = BoardEntry {
            time_s: None,
            period: None,
            service_date: day.0,
            service_offset_s: day.1,
            trip: vehicle.id(),
            route: vehicle.route(),
            route_type: vehicle.route_type(),
            short_name,
            long_name,
            headsign: vehicle.headsign(),
            wheelchair_accessible: vehicle.wheelchair_accessible(),
            stop_sequence: call.stop_sequence,
            estimated: !source.published(),
            evidence: EventEvidence::from_source(source, q.interpolation),
        };
        let offset = i64::from(day.1) + i64::from(time);
        let from = i64::from(q.start_s);
        let until = i64::from(q.end_s);
        let strict = !q.allow_estimates;
        let mut periods = vehicle.frequencies().enumerate().peekable();
        if periods.peek().is_none() {
            if (from..until).contains(&offset) && self.count(1, strict && entry.estimated)? {
                let time = offset as i32;
                self.keep(
                    q.max_results,
                    time,
                    BoardEntry {
                        time_s: Some(time),
                        ..entry
                    },
                    0,
                );
            }
            return Ok(());
        }
        for (index, (start, end, headway, exact)) in periods {
            cancel.check()?;
            if start < 0 || end <= start || headway <= 0 {
                return Err(invalid("invalid frequency period at stop"));
            }
            let start = i64::from(start) + offset;
            let end = i64::from(end) + offset;
            let left = start.max(from);
            let right = end.min(until);
            if left >= right {
                continue;
            }
            let period = Period {
                start_s: i32::try_from(start)
                    .map_err(|_| invalid("frequency start out of range"))?,
                end_s: i32::try_from(end).map_err(|_| invalid("frequency end out of range"))?,
                headway_s: headway,
                exact,
            };
            let mut item = BoardEntry {
                period: Some(period),
                estimated: entry.estimated || !exact,
                ..entry
            };
            if !exact {
                if self.count(1, strict)? {
                    self.keep(q.max_results, left as i32, item, index);
                }
                continue;
            }
            // Count an exact series arithmetically, without materializing
            // all trips between midnight and the requested time.
            let step = i64::from(headway);
            let first = start + ((left - start + step - 1) / step) * step;
            if first >= right {
                continue;
            }
            let count = 1 + (right - 1 - first) / step;
            if self.count(count as u64, strict && item.estimated)? {
                let mut at = first;
                while at < right {
                    item.time_s = Some(at as i32);
                    if !self.keep(q.max_results, at as i32, item, index) {
                        break;
                    }
                    at += step;
                }
            }
        }
        Ok(())
    }
}

impl Engine {
    /// Look up the dated pickup or drop-off board. Known stops can have
    /// empty boards. Unknown keys and invalid time ranges return errors.
    pub fn stop_board(&self, q: &StopBoardRequest) -> Result<StopBoard<'_>, String> {
        self.stop_board_with_cancel(q, &CancelToken::new())
    }

    /// As [stop_board](Self::stop_board), with cooperative cancellation.
    pub fn stop_board_with_cancel(
        &self,
        q: &StopBoardRequest,
        cancel: &CancelToken,
    ) -> Result<StopBoard<'_>, String> {
        checkpoint(cancel)?;
        if q.start_s >= q.end_s || q.end_s > 48 * 3600 {
            return Err("require 0 <= start_s < end_s <= 172800".into());
        }
        if !(1..=4096).contains(&q.max_results) {
            return Err("expected max_results in 1..4096".into());
        }
        viafold_kernel::validate_date(q.date).map_err(|e| e.to_string())?;
        let layer = self
            .network
            .transit()
            .ok_or("stop board requires a transit network")?;
        let platform = layer
            .platform(&q.feed, &q.stop)
            .ok_or("unknown feed or stop")?;
        let (feed, stop) = platform
            .id()
            .split_once(':')
            .ok_or("stop without feed namespace")?;
        let mut dates = if q.adjacent_days {
            crate::calendar::origins(layer.agency_timezone(), q.date)?
        } else {
            Vec::new()
        };
        dates.push((q.date, 0));
        let mut pending = Pending {
            matched: 0,
            excluded: 0,
            heap: BinaryHeap::new(),
        };
        for day in dates {
            if day.1 >= q.end_s as i32 {
                continue;
            }
            platform
                .visit_calls(
                    day.0,
                    q.event == StopEvent::Departure,
                    q.interpolation == Interpolation::EqualStops,
                    cancel,
                    |vehicle, call| pending.consider(q, day, vehicle, call, cancel),
                )
                .map_err(|e| e.to_string())?;
        }
        let entries: Vec<_> = pending
            .heap
            .into_sorted_vec()
            .into_iter()
            .map(|r| r.entry)
            .collect();
        checkpoint(cancel)?;
        Ok(StopBoard {
            date: q.date,
            feed,
            stop,
            name: platform.name(),
            wheelchair_boarding: platform.wheelchair_boarding(),
            event: q.event,
            matched: pending.matched,
            excluded_estimates: pending.excluded,
            truncated: pending.matched > entries.len() as u64,
            entries,
        })
    }
}
