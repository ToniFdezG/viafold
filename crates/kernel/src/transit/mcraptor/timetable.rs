// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Request-local tables for the fare search. All workers share the clocks.
//! The temporary stop marks are dropped before the search starts.

mod departures;

use self::departures::Departures;
use crate::transit::bitset::BitSet;
use crate::transit::layer::{Pattern, TransitLayer, TripSchedule};
use crate::transit::links::Runs;
use crate::transit::raptor::DrawPlan;
use crate::transit::{PATTERNS_PER_CHECK, RECORDS_PER_CHECK};
use crate::{CancelToken, RouteError};
use std::sync::Arc;

pub(crate) struct Schedules {
    /// Patterns selected by the route, mode and service filters.
    pub(super) allowed: Vec<bool>,
    /// Active service IDs used by the direct scan.
    pub(super) active: Vec<bool>,
    /// Every worker draws its own offsets in this shared order.
    pub(super) draw_plan: Arc<DrawPlan>,
    pub(super) tables: Vec<Service>,
    pub(super) links: Runs,
}

pub(super) enum Service {
    Scheduled(Timetable),
    Frequency(Box<[Template]>),
    Direct,
}

/// Preserve the original index for the Monte Carlo draw, even when
/// some templates are inactive on the requested date.
#[derive(Copy, Clone)]
pub(super) struct Template {
    pub(super) index: u32,
    /// Lower bound at the first possible alighting. Keep the full
    /// scan when this is i32::MIN, even if it is the actual bound.
    pub(super) earliest_arrival: i32,
}

impl Template {
    /// Select only active templates. A pattern can mix a few active
    /// trips with a much larger set of inactive services.
    fn for_pattern(
        pattern: &Pattern,
        active: &[bool],
        cancel: &CancelToken,
    ) -> Result<Box<[Self]>, RouteError> {
        let mut count = 0;
        for block in pattern.trips.chunks(RECORDS_PER_CHECK) {
            cancel.check()?;
            count += block.iter().filter(|t| active[t.service as usize]).count();
        }
        let mut templates = Vec::with_capacity(count);
        for (i, t) in pattern.trips.iter().enumerate() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            if active[t.service as usize] {
                templates.push(Self::new(i as u32, t, cancel)?);
            }
        }
        Ok(templates.into_boxed_slice())
    }

    fn new(index: u32, t: &TripSchedule, cancel: &CancelToken) -> Result<Self, RouteError> {
        let settled = settled_from(t.arrivals(), cancel)?;
        // The first possible drop-off is at position 1. Its template
        // clock is a lower bound only on a nondecreasing suffix. Check
        // that both extremes stay representable for all drawn offsets.
        let mut start = i32::MAX;
        let mut end = i32::MIN;
        for (i, f) in t.frequencies.iter().enumerate() {
            cancel.check_every(i, RECORDS_PER_CHECK)?;
            start = start.min(f.start);
            end = end.max(f.end);
        }
        let arrivals = t.arrivals();
        let earliest_arrival = match (arrivals.get(1), arrivals.last()) {
            (Some(a), Some(b)) if settled <= 1 && b.checked_add(end).is_some() => {
                a.checked_add(start).unwrap_or(i32::MIN)
            }
            _ => i32::MIN,
        };
        Ok(Self {
            index,
            earliest_arrival,
        })
    }
}

/// Map one active rank to its original clocks in the graph.
struct ScheduledTrip {
    index: u32,
    /// Position after the last decreasing arrival, or zero.
    settled: u32,
}

pub(super) struct Timetable {
    trips: Box<[ScheduledTrip]>,
    departures: Departures,
    visits: Box<[Visit]>,
}

/// Two independent facts. A stop can occur three or more times.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Visit {
    pub(super) earlier: bool,
    pub(super) later: bool,
}

impl Schedules {
    pub(crate) fn new(
        layer: &TransitLayer,
        allowed: Vec<bool>,
        active: Vec<bool>,
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        let draw_plan = Arc::new(DrawPlan::new(layer, cancel)?);
        let links = Runs::new(layer, &allowed, &active, cancel)?;
        let mut tables = Vec::with_capacity(layer.patterns.len());
        let mut seen = None;
        for (pi, p) in layer.patterns.iter().enumerate() {
            cancel.check_every(pi, PATTERNS_PER_CHECK)?;
            let table = match (allowed[pi], p.has_schedules, p.has_frequencies) {
                (true, true, false) => {
                    let marks = seen.get_or_insert_with(|| BitSet::new(layer.stop_ids.len()));
                    Timetable::for_pattern(p, &active, marks, cancel)?
                        .map_or(Service::Direct, Service::Scheduled)
                }
                (true, false, true) => {
                    Service::Frequency(Template::for_pattern(p, &active, cancel)?)
                }
                _ => Service::Direct,
            };
            tables.push(table);
        }
        cancel.check()?;
        Ok(Self {
            allowed,
            active,
            draw_plan,
            links,
            tables,
        })
    }
}

impl Timetable {
    fn for_pattern(
        p: &Pattern,
        active: &[bool],
        seen: &mut BitSet,
        cancel: &CancelToken,
    ) -> Result<Option<Self>, RouteError> {
        // The general scan handles incomplete columns.
        let n = p.stops.len();
        let mut trips = Vec::new();
        for (i, trip) in p.trips.iter().enumerate() {
            cancel.check_every(i, RECORDS_PER_CHECK)?;
            let arrivals = trip.arrivals();
            if trip.is_frequency() || trip.departures().len() != n || arrivals.len() != n {
                return Ok(None);
            }
            if active[trip.service as usize] {
                trips.push(ScheduledTrip {
                    index: i as u32,
                    settled: settled_from(arrivals, cancel)?,
                });
            }
        }
        let departures = Departures::new(
            &trips,
            n,
            |t| p.trips[t.index as usize].departures(),
            cancel,
        )?;
        let visits = if trips.is_empty() {
            Box::default()
        } else {
            visits(&p.stops, seen, cancel)?
        };
        Ok(Some(Self {
            trips: trips.into_boxed_slice(),
            departures,
            visits,
        }))
    }

    /// Number of active trips in the original order.
    pub(super) fn len(&self) -> usize {
        self.trips.len()
    }

    /// Arrival at this position and whether all later arrivals are in order.
    #[inline]
    pub(super) fn arrival(&self, pattern: &Pattern, rank: usize, pos: usize) -> (i32, bool) {
        let trip = &self.trips[rank];
        (
            pattern.trips[trip.index as usize].times.at(pos, false),
            pos as u32 >= trip.settled,
        )
    }

    #[inline]
    pub(super) fn first_later(
        &self,
        pattern: &Pattern,
        pos: usize,
        earliest: i32,
        hint: usize,
    ) -> Option<(usize, i32)> {
        self.departures
            .first_later(&self.trips, pattern.stops.len(), pos, earliest, hint, |t| {
                pattern.trips[t.index as usize].times.at(pos, true)
            })
    }

    pub(super) fn visit(&self, pos: usize) -> Visit {
        self.visits.get(pos).copied().unwrap_or_default()
    }
}

/// Scan back to the last decrease. Include the first clock of the
/// next block in each comparison across a block boundary.
fn settled_from(arrivals: &[i32], cancel: &CancelToken) -> Result<u32, RouteError> {
    let mut end = arrivals.len().saturating_sub(1);
    while end > 0 {
        let start = end.saturating_sub(RECORDS_PER_CHECK);
        if let Some(i) = arrivals[start..=end]
            .windows(2)
            .rposition(|pair| pair[0] > pair[1])
        {
            return Ok((start + i + 1) as u32);
        }
        end = start;
        if end > 0 {
            cancel.check()?;
        }
    }
    Ok(0)
}

/// The forward pass leaves a mark for each distinct stop. In reverse
/// order only its final occurrence can take the mark. On success every
/// mark is clear for the next pattern. On cancellation drop the scratch.
fn visits(
    stops: &[u32],
    seen: &mut BitSet,
    cancel: &CancelToken,
) -> Result<Box<[Visit]>, RouteError> {
    let mut flags = Box::<[Visit]>::default();
    for (i, &stop) in stops.iter().enumerate() {
        cancel.check_every(i, RECORDS_PER_CHECK)?;
        if seen.get(stop as usize) {
            if flags.is_empty() {
                flags = vec![Visit::default(); stops.len()].into_boxed_slice();
            }
            flags[i].earlier = true;
        } else {
            seen.set(stop as usize);
        }
    }
    for (i, &stop) in stops.iter().enumerate().rev() {
        cancel.check_every(i, RECORDS_PER_CHECK)?;
        if !seen.take(stop as usize) {
            flags[i].later = true;
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests;
