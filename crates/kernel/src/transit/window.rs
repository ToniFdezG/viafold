//! Bring selected neighbouring service dates onto the anchor clock.
//! This is an ephemeral search view. No GTFS IDs or static calendars change.
use super::layer::{Service, TransitLayer, TripSchedule};
use crate::{Network, RouteError};
use std::collections::{HashMap, HashSet};

/// Reuse the static RNG slot for a template that is inactive on the
/// anchor date. Each additional dated instance needs independent draws.
#[derive(Clone, Debug)]
pub(super) struct DrawSource {
    pub pattern: usize,
    pub original: usize,
    pub inactive: Vec<Option<usize>>,
}

/// A query-only schedule on a single elapsed axis. A date offset is the
/// difference of GTFS day origins in *seconds*, including clock changes.
/// Keep this view with its provenance. Save the original network instead.
pub struct CalendarWindow {
    network: Network,
    // At most a few contiguous blocks of patterns, one per contributing date.
    origins: Vec<(usize, u32, i32)>,
}

impl CalendarWindow {
    /// Borrow the network for searches on the anchor date only.
    pub fn network(&self) -> &Network {
        &self.network
    }
    /// Return the GTFS service date and offset for the actual selected vehicle.
    /// Subtract the offset from a query clock to recover a GTFS event clock.
    pub fn source(&self, pattern: u32) -> (u32, i32) {
        let i = self
            .origins
            .partition_point(|(start, ..)| *start <= pattern as usize);
        let (_, date, offset) = self.origins[i - 1];
        (date, offset)
    }
}

fn invalid(s: &str) -> RouteError {
    RouteError::Invalid(s.to_owned())
}

/// Add only active trips overlapping [0, through_s] on the anchor clock.
/// The caller supplies distinct adjacent dates and their UTC origin offsets.
/// Retain the full trajectory of each selected vehicle, including any calls
/// preceding the anchor. Streets, stop distances and anchor trips are shared.
pub fn calendar_window(
    network: &Network,
    anchor: u32,
    days: &[(u32, i32)],
    through_s: i32,
) -> Result<CalendarWindow, RouteError> {
    let (base, _) = network.transit_parts()?;
    crate::validate_date(anchor)?;
    if !base.window_days.is_empty() {
        return Err(invalid("expected a base timetable"));
    }
    if days.len() > 6 || !(0..=52 * 3600).contains(&through_s) {
        return Err(invalid("invalid adjacent day search horizon"));
    }
    let mut previous = None;
    let mut dates = HashSet::from([anchor]);
    for &(d, offset) in days {
        crate::validate_date(d)?;
        if !dates.insert(d)
            || offset.unsigned_abs() > 4 * 86_400
            || offset == 0
            || (d < anchor) != (offset < 0)
            || previous.is_some_and(|(key, s)| d <= key || offset <= s)
        {
            return Err(invalid("invalid or duplicate calendar origin"));
        }
        previous = Some((d, offset));
    }
    let mut latest = 0;
    for trip in base.patterns.iter().flat_map(|p| p.trips.iter()) {
        let last = trip.departures.last().copied().unwrap_or_default();
        let end = trip
            .frequencies
            .iter()
            .map(|f| f.end.saturating_add(last))
            .max()
            .unwrap_or(last);
        // A negative template offset for a layover before the first
        // departure is not a negative service-day clock.
        let invalid_start = if trip.is_frequency() {
            trip.frequencies.iter().any(|f| f.start < 0)
        } else {
            trip.arrivals.first().is_none_or(|&t| t < 0)
        };
        if end > 48 * 3600 || invalid_start {
            return Err(invalid(
                "adjacent service days require clocks within 48 hours",
            ));
        }
        latest = latest.max(end);
    }
    let mut layer = base.clone();
    let mut origins = vec![(0, anchor, 0)];
    let mut services = HashMap::new();
    for &(date, offset) in days {
        if offset + latest < 0 || offset > through_s && !base.has_frequencies {
            continue;
        }
        let first = layer.patterns.len();
        append_day(
            &mut layer,
            base,
            anchor,
            date,
            offset,
            through_s,
            &mut services,
        )?;
        if first < layer.patterns.len() {
            use super::matrix::days_from_civil;
            layer
                .window_days
                .push((first, days_from_civil(date) - days_from_civil(anchor)));
            origins.push((first, date, offset));
        }
    }
    Ok(CalendarWindow {
        network: network.derived(layer, network.scenario().clone()),
        origins,
    })
}

fn append_day(
    layer: &mut TransitLayer,
    base: &TransitLayer,
    anchor: u32,
    date: u32,
    offset: i32,
    through_s: i32,
    services: &mut HashMap<u32, u32>,
) -> Result<(), RouteError> {
    let weekday = super::matrix::weekday(date);
    let anchor_weekday = super::matrix::weekday(anchor);
    let active: Vec<_> = base
        .services
        .iter()
        .map(|s| s.active_on(date, weekday))
        .collect();
    if !active.iter().any(|&v| v) {
        return Ok(());
    }
    for (pi, p) in base.patterns.iter().enumerate() {
        if !p.services.iter().any(|&s| active[s as usize]) {
            continue;
        }
        let mut trips = Vec::new();
        let mut inactive = Vec::new();
        for (ti, t) in p.trips.iter().enumerate() {
            if !active[t.service as usize] || !overlaps(t, offset, through_s) {
                continue;
            }
            // One common single-date calendar per source service is sufficient.
            // Pattern provenance records which dated instance was actually used.
            let service = *services.entry(t.service).or_insert_with(|| {
                let key = layer.services.len() as u32;
                layer.services.push(Service {
                    calendar: None,
                    exceptions: HashMap::from([(anchor, true)]),
                });
                layer
                    .service_ids
                    .push(base.service_ids[t.service as usize].clone());
                key
            });
            let mut shifted = t.clone();
            shifted.service = service;
            let adjust = |value: &mut i32| -> Result<(), RouteError> {
                *value = value
                    .checked_add(offset)
                    .ok_or_else(|| invalid("service clock overflow"))?;
                Ok(())
            };
            if t.is_frequency() {
                // Template call times are offsets from the first departure.
                for f in &mut shifted.frequencies {
                    adjust(&mut f.start)?;
                    adjust(&mut f.end)?;
                }
            } else {
                for v in shifted.arrivals.iter_mut().chain(&mut shifted.departures) {
                    adjust(v)?;
                }
            }
            if p.has_frequencies {
                inactive.push(
                    (t.is_frequency()
                        && !base.services[t.service as usize].active_on(anchor, anchor_weekday))
                    .then_some(ti),
                );
            }
            trips.push(shifted);
        }
        if !trips.is_empty() {
            let mut extra = p.clone();
            extra.trips = trips.into();
            if extra.trips.iter().any(TripSchedule::is_frequency) {
                layer.window_draws.push(DrawSource {
                    pattern: layer.patterns.len(),
                    original: pi,
                    inactive,
                });
            }
            super::update::append(layer, pi, extra);
        }
    }
    Ok(())
}

fn overlaps(t: &TripSchedule, offset: i32, through_s: i32) -> bool {
    if t.is_frequency() {
        // The sequence of random draws must be invariant to adjacent request
        // lengths. Keep the same set of templates even for a shorter batch.
        t.frequencies.iter().any(|f| {
            f.start.saturating_add(offset) <= 52 * 3600
                && f.end
                    .saturating_add(offset)
                    .saturating_add(*t.departures.last().unwrap_or(&0))
                    >= 0
        })
    } else {
        t.arrivals[0].saturating_add(offset) <= through_s
            && t.departures
                .last()
                .is_some_and(|v| v.saturating_add(offset) >= 0)
    }
}
