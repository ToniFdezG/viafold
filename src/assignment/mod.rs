//! Assign weighted travel demand without constructing a Cartesian matrix.
mod capacity;
pub use capacity::{CapacityRule, Crowding, Occupancy, VehicleCapacity};
mod flow;
mod frequency;
pub use frequency::{
    FrequencyAssignmentRequest, FrequencyAssignmentRow, FrequencyJourney, FrequencyPair,
};
mod tally;
mod types;
use crate::kernel::{JourneyOutcome, JourneyTrace, journey_traces};
use crate::{CancelToken, Engine, TravelMode, checkpoint, journey_matrix::Prepared};
use std::collections::BTreeMap;
pub use types::*;

const MAX_BATCH: usize = 4096;
const MAX_ROWS: usize = 1_000_000;

fn bounded_sink<Row>(
    cancel: &CancelToken,
    mut emit: impl FnMut(Row) -> Result<(), String>,
) -> impl FnMut(Row) -> Result<(), String> {
    let mut rows = 0;
    move |row| {
        checkpoint(cancel)?;
        rows += 1;
        if rows > MAX_ROWS {
            return Err("assignment exceeds output row limit".into());
        }
        emit(row)
    }
}

fn check_demand(q: &crate::JourneyMatrixRequest, demand: &[Demand]) -> Result<(), String> {
    q.check_axes()?;
    if q.mode != TravelMode::Transit {
        return Err("assignment requires transit mode with direct walks".into());
    }
    if !(1..=65536).contains(&q.cell_budget) || !(1..=65536).contains(&demand.len()) {
        return Err(
            "assignment requires 1..65536 demand records and cell_budget in 1..65536".into(),
        );
    }
    let mut total = 0.;
    for r in demand {
        if r.origin >= q.origins.len()
            || r.destination >= q.destinations.len()
            || r.sample >= q.at_s.len()
        {
            return Err("assignment demand index out of bounds".into());
        }
        total += r.passengers;
        if !(r.passengers > 0. && total.is_finite()) {
            return Err("expected positive finite passenger weights with a finite sum".into());
        }
    }
    Ok(())
}

impl Engine {
    /// Assign every demand record to its fastest feasible itinerary.
    /// Strict misses, unreachable pairs and direct trips remain separate.
    /// Discard partial output if the search or sink fails.
    pub fn assign(
        &self,
        q: &AssignmentRequest,
        emit: impl FnMut(AssignmentRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.assign_with_cancel(q, &CancelToken::new(), emit)
    }

    /// Like [assign](Self::assign), checking cancellation at batch and
    /// output boundaries and within the common detailed search.
    pub fn assign_with_cancel(
        &self,
        q: &AssignmentRequest,
        cancel: &CancelToken,
        emit: impl FnMut(AssignmentRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        checkpoint(cancel)?;
        check_demand(&q.query, &q.demand)?;
        let capacities = q
            .capacity
            .as_ref()
            .map(|plan| {
                let layer = self.network.transit().ok_or("capacity requires transit")?;
                capacity::Capacities::new(plan, layer, cancel)
            })
            .transpose()?;
        let prepared = q.query.prepare(self, cancel)?;
        let mut totals =
            tally::Tally::timetable(&prepared.network, q, prepared.params.timing.equal_stops);
        let mut send = bounded_sink(cancel, emit);
        let budget = MAX_BATCH.min(q.query.cell_budget);
        for (batch, demand) in q.demand.chunks(budget).enumerate() {
            checkpoint(cancel)?;
            let (traces, order) = search(&prepared, demand)?;
            let miss = JourneyTrace {
                outcome: JourneyOutcome::Unreachable,
                rides: Vec::new(),
            };
            for (i, &slot) in order.iter().enumerate() {
                checkpoint(cancel)?;
                let trace = slot.map_or(&miss, |index| &traces[index]);
                let row = totals.record(batch * budget + i, demand[i].passengers, trace)?;
                if q.by_pair {
                    send(AssignmentRow::Pair(row))?;
                }
            }
        }
        totals.finish(capacities.as_ref(), cancel, send)
    }
}

/// Search equal sparse keys once per batch in destination order for the
/// reverse bounds cache. Restore input order before adding any weights.
fn search(
    prepared: &Prepared<'_>,
    demand: &[Demand],
) -> Result<(Vec<JourneyTrace>, Vec<Option<usize>>), String> {
    let mut keys = Vec::with_capacity(demand.len());
    for (i, r) in demand.iter().enumerate() {
        keys.push(((r.destination, r.origin, r.sample), i));
    }
    keys.sort_unstable();
    let mut order = vec![None; demand.len()];
    let (mut origins, mut destinations, mut windows) = (Vec::new(), Vec::new(), Vec::new());
    let mut last = None;
    for (key, i) in keys {
        let (j, k, s) = key;
        let (Some(a), Some(b)) = (prepared.origins[k], prepared.destinations[j]) else {
            continue;
        };
        if last != Some(key) {
            origins.push(a);
            destinations.push(b);
            windows.push(prepared.windows[s]);
            last = Some(key);
        }
        order[i] = Some(origins.len() - 1);
    }
    let traces = if origins.is_empty() {
        Vec::new()
    } else {
        journey_traces(
            &prepared.network,
            &origins,
            &destinations,
            &windows,
            &prepared.params,
        )
        .map_err(|e| e.to_string())?
    };
    Ok((traces, order))
}
