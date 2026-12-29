//! Expected passenger movements under stationary service rates.
use super::{
    AssignmentRow, AssignmentSummary, Demand, MAX_BATCH, RouteLoad, SegmentLoad, StopLoad,
    bounded_sink, check_demand, tally::Tally,
};
use crate::kernel::{ExpectedTime, FrequencyDemand, FrequencyResult, frequency_assignment};
use crate::{CancelToken, Engine, JourneyMatrixRequest, checkpoint, journey_matrix::Prepared};
use serde::{Deserialize, Serialize};

/// Split sparse transit demand across suitable lines at each boarding.
/// All service bands use the same duration and travel policy.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrequencyAssignmentRequest {
    /// Transit query with departure band starts in `at_s`. Requires
    /// estimates and one to eight rides. Deadlines are unsupported.
    pub query: JourneyMatrixRequest,
    /// Length of each half-open service band in seconds.
    pub window_s: u32,
    /// Each row contributes its full weight, including duplicate pairs.
    pub demand: Vec<Demand>,
    /// Emit one estimate per record before the aggregate rows.
    #[serde(default)]
    pub by_pair: bool,
}

/// Output order mirrors timetable assignment. A pooled strategy cannot
/// identify a particular run or compare it against vehicle capacity.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FrequencyAssignmentRow<'a> {
    /// One input record in order, when requested.
    Pair(FrequencyPair),
    /// Occupied segment pooled across all input records.
    Segment(SegmentLoad<'a>),
    /// Expected entries and exits at a platform.
    Stop(StopLoad<'a>),
    /// Weighted use of a line in one direction.
    Route(RouteLoad<'a>),
    /// Final totals across all demand records.
    Summary(AssignmentSummary),
}

/// Per-traveler result for one sparse record.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct FrequencyPair {
    /// Zero-based index in the demand list.
    pub index: usize,
    /// Weight supplied by the caller.
    pub passengers: f64,
    /// Walking or transit expectations, or a miss under the travel policy.
    pub journey: FrequencyJourney,
}

/// A stationary strategy has no passenger departure or arrival clock.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FrequencyJourney {
    /// No permitted strategy meets the limits.
    Unreachable,
    /// Travel expectations under the selected service rates.
    Found {
        /// Mean door-to-door duration in seconds.
        total_s: f64,
        /// Mean walking time, including station connections.
        walking_s: f64,
        /// Mean wait in seconds, including boarding and change margins.
        waiting_s: f64,
        /// Mean vehicle time in seconds, including intermediate dwell.
        riding_s: f64,
        /// Expected boardings. Zero means a direct walk.
        boardings: f64,
        /// True for every transit strategy, false for a direct walk.
        estimated: bool,
    },
}

impl From<Option<ExpectedTime>> for FrequencyJourney {
    fn from(outcome: Option<ExpectedTime>) -> Self {
        match outcome {
            None => Self::Unreachable,
            Some(t) => Self::Found {
                total_s: t.total_s(),
                walking_s: t.walking_s,
                waiting_s: t.waiting_s,
                riding_s: t.riding_s,
                boardings: t.boardings,
                estimated: t.boardings > 0.,
            },
        }
    }
}

impl FrequencyAssignmentRequest {
    fn prepare<'a>(
        &self,
        engine: &'a Engine,
        cancel: &CancelToken,
    ) -> Result<Prepared<'a>, String> {
        let q = &self.query;
        check_demand(q, &self.demand)?;
        if q.arrive_by || !q.allow_estimates || !(1..=8).contains(&q.limits.rides) {
            return Err(
                "frequency assignment requires departure bands, estimates and 1..8 rides".into(),
            );
        }
        let end = q
            .at_s
            .iter()
            .copied()
            .max()
            .unwrap_or_default()
            .checked_add(self.window_s)
            .filter(|&t| self.window_s > 0 && t <= q.limits.clock_end())
            .ok_or("expected a positive band within the service clock")?;
        let mut prepared = q.prepare_through(engine, cancel, end - 1)?;
        // Unlike the timetable scan this model compares the complete
        // expectation with the inclusive horizon before loading it.
        prepared.params.max_trip_duration = q.limits.trip_minutes as i32;
        Ok(prepared)
    }

    fn search(
        &self,
        prepared: &Prepared,
        demand: &[Demand],
    ) -> Result<(FrequencyResult, Vec<Option<usize>>), String> {
        let mut input = Vec::with_capacity(demand.len());
        let mut order = Vec::with_capacity(demand.len());
        for r in demand {
            let (Some(origin), Some(destination)) = (
                prepared.origins[r.origin],
                prepared.destinations[r.destination],
            ) else {
                order.push(None);
                continue;
            };
            order.push(Some(input.len()));
            input.push(FrequencyDemand {
                origin,
                destination,
                start_s: prepared.windows[r.sample].start_s,
                passengers: r.passengers,
            });
        }
        let result = if input.is_empty() {
            FrequencyResult::default()
        } else {
            frequency_assignment(&prepared.network, &input, self.window_s, &prepared.params)
                .map_err(|e| e.to_string())?
        };
        Ok((result, order))
    }
}

impl Engine {
    /// Assign riders to the first suitable line at each boarding.
    /// This estimates rates and loads. It cannot certify a timed connection.
    /// Discard any partial rows after an error.
    pub fn assign_frequency(
        &self,
        q: &FrequencyAssignmentRequest,
        emit: impl FnMut(FrequencyAssignmentRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.assign_frequency_with_cancel(q, &CancelToken::new(), emit)
    }

    /// Like [assign_frequency](Self::assign_frequency), with cooperative
    /// cancellation in the search, flow accumulation and output.
    pub fn assign_frequency_with_cancel(
        &self,
        q: &FrequencyAssignmentRequest,
        cancel: &CancelToken,
        emit: impl FnMut(FrequencyAssignmentRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        checkpoint(cancel)?;
        let prepared = q.prepare(self, cancel)?;
        let mut totals = Tally::new(
            &prepared.network,
            q.query.date,
            prepared.params.timing.equal_stops,
        );
        let mut send = bounded_sink(cancel, emit);
        let budget = MAX_BATCH.min(q.query.cell_budget);
        for (batch, demand) in q.demand.chunks(budget).enumerate() {
            checkpoint(cancel)?;
            let (result, order) = q.search(&prepared, demand)?;
            for (i, slot) in order.into_iter().enumerate() {
                checkpoint(cancel)?;
                let time = slot.and_then(|k| result.pairs[k]);
                let passengers = demand[i].passengers;
                totals.expected(passengers, time)?;
                if q.by_pair {
                    send(FrequencyAssignmentRow::Pair(FrequencyPair {
                        index: batch * budget + i,
                        passengers,
                        journey: time.into(),
                    }))?;
                }
            }
            for ride in &result.rides {
                checkpoint(cancel)?;
                totals.pooled(ride)?;
            }
        }
        totals.finish(None, cancel, |row| {
            send(match row {
                AssignmentRow::Segment(r) => FrequencyAssignmentRow::Segment(r),
                AssignmentRow::Stop(r) => FrequencyAssignmentRow::Stop(r),
                AssignmentRow::Route(r) => FrequencyAssignmentRow::Route(r),
                AssignmentRow::Summary(r) => FrequencyAssignmentRow::Summary(r),
                AssignmentRow::Pair(_) | AssignmentRow::Trip(_) => {
                    return Err("unexpected timetable detail in frequency assignment".into());
                }
            })
        })
    }
}
