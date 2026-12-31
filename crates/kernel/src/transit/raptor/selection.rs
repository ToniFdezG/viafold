// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Timetable selection before a matrix starts routing origins. A batch
//! reuses the service date and refreshes the eligible frequency periods
//! for each departure. Cancellation belongs to that entire batch.

use super::{
    grouped, DrawPlan, Filtered, RunningTrips, Template, TransitLayer, MINIMUM_BOARD_WAIT_SEC,
};
use crate::transit::links::Runs;
use crate::transit::{PATTERNS_PER_CHECK, RECORDS_PER_CHECK};
use crate::{CancelToken, RouteError};
use std::sync::Arc;

/// All headway draws are made in network order, even for an excluded pattern.
fn check_headways(layer: &TransitLayer, cancel: &CancelToken) -> Result<(), RouteError> {
    // FrequencyRandomOffsets.randomize draws an offset for every entry
    // of every frequency trip of the network with nextInt(headway),
    // which throws for a headway that is not positive: R5 then fails
    // every search that reaches a stop. Viafold fails the request.
    if let Some((trip, h)) = layer.non_positive_headway(cancel)? {
        return Err(RouteError::Invalid(format!(
            "trip '{trip}' runs by frequency with a headway_secs of {h}; public \
             transport cannot be routed on a network with such an entry: give it a \
             positive headway_secs in frequencies.txt and build the network again"
        )));
    }
    Ok(())
}

/// Keep the same input errors without preparing a second timetable.
pub(in crate::transit) fn check_mc_timetable(
    layer: &TransitLayer,
    active: &[bool],
    allowed: &[bool],
    cancel: &CancelToken,
) -> Result<(), RouteError> {
    check_headways(layer, cancel)?;
    for (pi, p) in layer.patterns.iter().enumerate() {
        cancel.check_every(pi, PATTERNS_PER_CHECK)?;
        if !allowed[pi] {
            continue;
        }
        for trips in p.trips.chunks(RECORDS_PER_CHECK) {
            cancel.check()?;
            for trip in trips {
                if active[trip.service as usize] {
                    trip.check_stop_count(p.stops.len())
                        .map_err(RouteError::Invalid)?;
                }
            }
        }
    }
    cancel.check()
}

/// Size the flat reference array without retaining unused capacity per pattern.
/// Only a cold or uncached pattern needs to visit trips for this count.
fn scheduled_count(
    layer: &TransitLayer,
    calendar: &super::order::Calendar,
    active: &[bool],
    allowed: &[bool],
    cancel: &CancelToken,
) -> Result<usize, RouteError> {
    let mut total = 0;
    for (pi, p) in layer.patterns.iter().enumerate() {
        cancel.check_every(pi, PATTERNS_PER_CHECK)?;
        if !allowed[pi] || !p.has_schedules {
            continue;
        }
        if let Some(order) = calendar.ready(pi) {
            total += order.len();
        } else {
            for group in p.trips.chunks(RECORDS_PER_CHECK) {
                cancel.check()?;
                total += group
                    .iter()
                    .filter(|t| active[t.service as usize] && !t.is_frequency())
                    .count();
            }
        }
    }
    Ok(total)
}

impl<'a> Filtered<'a> {
    /// Select running trips only on patterns allowed for this request.
    pub fn new(
        layer: &'a TransitLayer,
        active: &[bool],
        allowed: &[bool],
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        check_headways(layer, cancel)?;
        #[cfg(test)]
        super::preparation::FAST.set(super::preparation::FAST.get() + 1);
        let calendar = layer
            .departure_orders
            .calendar(active, layer.patterns.len());
        let mut f = Filtered {
            draw_plan: Arc::new(DrawPlan::new(layer, cancel)?),
            patterns: Vec::with_capacity(layer.patterns.len()),
            scheduled: Vec::with_capacity(scheduled_count(
                layer, &calendar, active, allowed, cancel,
            )?),
            selected: Vec::new(),
            groups: Vec::new(),
            links: Default::default(),
            running_scheduled: vec![false; layer.patterns.len()],
            running_frequency: vec![false; layer.patterns.len()],
        };
        for (pi, p) in layer.patterns.iter().enumerate() {
            cancel.check_every(pi, PATTERNS_PER_CHECK)?;
            if !allowed[pi] {
                f.patterns.push(None);
                continue;
            }
            let cached = calendar.ready(pi);
            let begin = f.scheduled.len();
            let mut freq = Vec::new();
            let order = if let Some(order @ super::Order::Split(plan)) =
                cached.filter(|o| o.len() == p.trips.len())
            {
                // Each trip is scheduled and active. The cached ranks are
                // graph indices, and all stop counts were checked on admission.
                for (ti, &rank) in plan.ranks.iter().enumerate() {
                    cancel.check_every(ti, RECORDS_PER_CHECK)?;
                    f.scheduled.push(p.trips[rank as usize].times.clocks());
                }
                order.clone()
            } else {
                for (ti, t) in p.trips.iter().enumerate() {
                    cancel.check_every(ti, RECORDS_PER_CHECK)?;
                    if active[t.service as usize] {
                        t.check_stop_count(p.stops.len())
                            .map_err(RouteError::Invalid)?;
                        if t.is_frequency() {
                            freq.push(Template::new(ti, t));
                        } else {
                            f.scheduled.push(t.times.clocks());
                        }
                    }
                }
                let stops = p.stops.len();
                calendar.order(pi, stops, &mut f.scheduled[begin..], cancel)?
            };
            let start = f.selected.len();
            f.selected.extend(0..freq.len() as u32);
            f.patterns.push(Some(RunningTrips {
                scheduled: begin..f.scheduled.len(),
                order,
                templates: freq,
                selected: start..f.selected.len(),
            }));
            f.running_frequency[pi] = p.has_frequencies;
            f.running_scheduled[pi] = p.has_schedules;
        }
        f.links = Runs::new(layer, &f.running_scheduled, active, cancel)?;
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
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        cancel.check()?;
        if !layer.has_frequencies {
            return Ok(());
        }
        self.groups.resize_with(layer.patterns.len(), Vec::new);
        let earliest = i64::from(start) + i64::from(MINIMUM_BOARD_WAIT_SEC);
        let latest = i64::from(start) + i64::from(minutes - 1) * 60 + i64::from(max_secs);
        self.selected.clear();
        for (pi, pat) in self.patterns.iter_mut().enumerate() {
            cancel.check_every(pi, PATTERNS_PER_CHECK)?;
            let Some(running) = pat else { continue };
            let first_slot = self.selected.len();
            for (k, template) in running.templates.iter().enumerate() {
                cancel.check_every(k, RECORDS_PER_CHECK)?;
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
        cancel.check()
    }
}
