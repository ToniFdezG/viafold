//! Apply schedule changes on a private timetable view. Co-located patterns
//! and their shared streets and transfer distances remain unchanged.
use super::layer::{Pattern, Service, TransitLayer, TripSchedule};
use crate::{Network, RouteError};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// One event in seconds on the service clock, or a signed delay.
#[derive(Clone, Copy, Debug)]
pub enum Prediction {
    /// Seconds after the origin of the requested GTFS service day.
    Time(i32),
    /// Signed offset from this event's static timetable clock.
    Delay(i32),
}

/// What the provider reports at this call.
#[derive(Clone, Copy, Debug)]
pub enum CallChange {
    /// Only this vehicle skips boarding and alighting. The delay propagates.
    Skip,
    /// Revert to scheduled times from this point until the next prediction.
    NoData,
    /// Update at least one arrival or departure time.
    Predict {
        /// Prediction for arrival.
        arrival: Option<Prediction>,
        /// Prediction for departure.
        departure: Option<Prediction>,
    },
}

/// A stop reference and the change to this vehicle's call.
#[derive(Clone, Debug)]
pub struct CallUpdate {
    /// Original stop_sequence. Required at repeated stop IDs.
    pub sequence: Option<u32>,
    /// Unscoped GTFS stop_id. If both selectors are present they must agree.
    pub stop: Option<String>,
    /// Update semantics.
    pub change: CallChange,
}

/// Dated updates to a single scheduled trip within its feed namespace.
#[derive(Clone, Debug, Default)]
pub struct TripUpdate {
    /// Unscoped GTFS trip_id.
    pub trip: String,
    /// Optional route identity cross-check.
    pub route: Option<String>,
    /// Optional GTFS direction_id cross-check.
    pub direction: Option<u32>,
    /// Optional scheduled first departure, as service seconds.
    pub start_s: Option<i32>,
    /// Canceled and deleted trips have no replacement on this date.
    pub cancelled: bool,
    /// Trip-level delay until a more specific prediction.
    pub delay_s: Option<i32>,
    /// Updates in strictly increasing order of calls.
    pub calls: Vec<CallUpdate>,
}

fn invalid(message: &str) -> RouteError {
    RouteError::Invalid(message.to_owned())
}

/// Resolve the *original* sequence, never a dense array position.
fn position(
    layer: &TransitLayer,
    p: &Pattern,
    t: &TripSchedule,
    c: &CallUpdate,
) -> Result<usize, RouteError> {
    let id = |i: usize| {
        layer.stop_ids[p.stops[i] as usize]
            .split_once(':')
            .map(|x| x.1)
    };
    if let Some(seq) = c.sequence {
        let i = if t.sequence == 0 {
            seq.checked_sub(1)
                .map(|v| v as usize)
                .filter(|&v| v < p.stops.len())
        } else {
            layer.sequences[t.sequence as usize - 1]
                .binary_search(&seq)
                .ok()
        }
        .ok_or_else(|| invalid("unknown stop_sequence"))?;
        if c.stop.as_deref().is_some_and(|s| Some(s) != id(i)) {
            return Err(invalid("stop_id and stop_sequence disagree"));
        }
        Ok(i)
    } else {
        let stop = c
            .stop
            .as_deref()
            .ok_or_else(|| invalid("missing call identifier"))?;
        let mut positions = (0..p.stops.len()).filter(|&i| id(i) == Some(stop));
        let i = positions
            .next()
            .ok_or_else(|| invalid("stop_id is not on this trip"))?;
        if positions.next().is_some() {
            return Err(invalid("ambiguous stop_id requires stop_sequence"));
        }
        Ok(i)
    }
}

fn prediction(e: Prediction, base: i32) -> Result<i32, RouteError> {
    match e {
        Prediction::Delay(d) => Ok(d),
        Prediction::Time(at) => at
            .checked_sub(base)
            .ok_or_else(|| invalid("delay out of range")),
    }
}

fn shifted(base: i32, delay: Option<i32>) -> Result<i32, RouteError> {
    base.checked_add(delay.unwrap_or_default())
        .filter(|t| (0..172_800).contains(t))
        .ok_or_else(|| invalid("prediction outside the service clock"))
}

fn replacement(
    layer: &TransitLayer,
    p: &Pattern,
    t: &TripSchedule,
    u: &TripUpdate,
) -> Result<Pattern, RouteError> {
    if u.delay_s.is_none() && u.calls.is_empty() {
        return Err(invalid("empty scheduled trip update"));
    }
    let mut changed = t.clone();
    if changed.evidence.is_empty() {
        changed.evidence = vec![0; t.arrivals().len()].into_boxed_slice();
    }
    let mut pattern = p.clone();
    let mut previous = None;
    let mut events = Vec::with_capacity(u.calls.len());
    for c in &u.calls {
        let i = position(layer, p, t, c)?;
        if previous.is_some_and(|last| last >= i) {
            return Err(invalid("call updates out of sequence"));
        }
        previous = Some(i);
        events.push((i, c.change));
    }
    let mut events = events.into_iter().peekable();
    let mut delay = u.delay_s;
    for i in 0..p.stops.len() {
        let mut arrival_delay = delay;
        if let Some((_, action)) = events.next_if(|(pos, _)| *pos == i) {
            match action {
                CallChange::Skip => {
                    Arc::make_mut(&mut pattern.pickups)[i] = false;
                    Arc::make_mut(&mut pattern.dropoffs)[i] = false;
                }
                CallChange::NoData => {
                    arrival_delay = None;
                    delay = None;
                }
                CallChange::Predict { arrival, departure } => {
                    if arrival.is_none() && departure.is_none() {
                        return Err(invalid("empty stop prediction"));
                    }
                    // If only departure was supplied, shift both events to keep dwell.
                    // An arrival alone carries its delay into the departure and onward.
                    let a = arrival
                        .map(|v| prediction(v, t.arrivals()[i]))
                        .transpose()?;
                    let d = departure
                        .map(|v| prediction(v, t.departures()[i]))
                        .transpose()?;
                    arrival_delay = a.or(d);
                    delay = d.or(a);
                }
            }
        }
        let a = shifted(t.arrivals()[i], arrival_delay)?;
        let d = shifted(t.departures()[i], delay)?;
        if a > d || i > 0 && a < changed.departures()[i - 1] {
            return Err(invalid("nonmonotone trip predictions"));
        }
        changed.times.set(i, a, d);
        if arrival_delay.is_some() {
            changed.evidence[i] |= 64;
        }
        if delay.is_some() {
            changed.evidence[i] |= 128;
        }
    }
    pattern.trips = vec![changed].into();
    Ok(pattern)
}

// One extra calendar per affected service for all original vehicles,
// plus a single-day calendar for their replacements.
fn split_service(layer: &mut TransitLayer, s: u32, date: u32) -> (u32, u32) {
    let mut other = layer.services[s as usize].clone();
    other.exceptions.insert(date, false);
    let today = Service {
        calendar: None,
        exceptions: HashMap::from([(date, true)]),
    };
    let index = layer.services.len() as u32;
    layer.services.extend([other, today]);
    let id = layer.service_ids[s as usize].clone();
    layer.service_ids.extend([id.clone(), id]);
    (index, index + 1)
}

// Keep each prediction in a one-vehicle pattern. A delayed departure may
// overtake its neighbour and break the FIFO assumption of a pattern scan.
pub(super) fn append(layer: &mut TransitLayer, original: usize, mut derived: Pattern) {
    let index = layer.patterns.len() as u32;
    crate::transit_scenario::refresh(&mut derived);
    for &stop in derived.stops.iter() {
        let ids = &mut layer.patterns_for_stop[stop as usize];
        if ids.last() != Some(&index) {
            ids.push(index);
        }
    }
    layer.pattern_route.push(layer.pattern_route[original]);
    layer.pattern_shape.push(layer.pattern_shape[original]);
    let cuts = layer.pattern_shape_cuts[original].clone();
    layer.pattern_shape_cuts.push(cuts);
    layer.patterns.push(derived);
}

/// Apply one consistent batch. Search caches are fresh. The input network
/// and all of its other service dates are preserved. Apply a later full
/// snapshot to the original static graph, never on top of a previous one.
pub fn apply_trip_updates(
    network: &Network,
    feed: &str,
    date: u32,
    updates: &[TripUpdate],
) -> Result<Network, RouteError> {
    let (base, _) = network.transit_parts()?;
    crate::validate_date(date)?;
    if !base.feed_ids.iter().any(|id| id == feed) {
        return Err(invalid("unknown update feed"));
    }
    let weekday = super::matrix::weekday(date);
    let mut pending = HashMap::with_capacity(updates.len());
    for update in updates {
        if update.trip.is_empty() || pending.insert(update.trip.as_str(), update).is_some() {
            return Err(invalid("expected one update per trip ID"));
        }
    }
    let mut layer = base.clone();
    let mut services = HashMap::new();
    let mut dirty = HashSet::new();
    for (pi, p) in base.patterns.iter().enumerate() {
        if pending.is_empty() {
            break;
        }
        if p.stops
            .first()
            .and_then(|&s| base.stop_ids[s as usize].split_once(':'))
            .map(|x| x.0)
            != Some(feed)
        {
            continue;
        }
        for (ti, t) in p.trips.iter().enumerate() {
            let Some(u) = pending.get(t.trip_id.as_str()).copied() else {
                continue;
            };
            if !base.services[t.service as usize].active_on(date, weekday) {
                continue;
            }
            if t.is_frequency() {
                return Err(invalid("a frequency template is not a dated vehicle"));
            }
            if u.route.as_ref().is_some_and(|r| r != &p.route_id)
                || u.direction
                    .is_some_and(|d| t.direction_id.map(u32::from) != Some(d))
                || u.start_s.is_some_and(|s| s != t.departures()[0])
            {
                return Err(invalid(
                    "trip descriptor conflicts with the static timetable",
                ));
            }
            pending.remove(t.trip_id.as_str());
            let (other, today) = *services
                .entry(t.service)
                .or_insert_with(|| split_service(&mut layer, t.service, date));
            layer.patterns[pi].trips[ti].service = other;
            dirty.insert(pi);
            if !u.cancelled {
                let mut pattern = replacement(base, p, t, u)?;
                pattern.trips[0].service = today;
                append(&mut layer, pi, pattern);
            }
        }
    }
    if !pending.is_empty() {
        return Err(invalid(
            "an update has no active scheduled trip in this feed",
        ));
    }
    for i in dirty {
        crate::transit_scenario::refresh(&mut layer.patterns[i]);
    }
    Ok(network.derived(layer, network.scenario().clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn predicted_time_is_a_boundary_when_interpolating_the_next_gap() {
        let trip = TripSchedule {
            wheelchair: 0,
            trip_id: "first".to_owned(),
            direction_id: None,
            block_id: None,
            headsign: None,
            evidence: vec![0, 3, 3 | 64 | 128, 3, 0].into_boxed_slice(),
            sequence: 0,
            service: 0,
            times: crate::transit::events::EventTimes::new(
                vec![100, 152, 290, 295, 300],
                vec![100, 152, 292, 295, 300],
            ),
            frequencies: Vec::new(),
        };
        // A prediction splits a block with three missing GTFS clocks.
        assert_eq!(trip.clock(1, false, true), 195);
        assert_eq!(trip.clock(2, false, true), 290);
        assert_eq!(trip.clock(2, true, true), 292);
        assert_eq!(trip.clock(3, true, true), 296);
        assert_eq!(trip.clock(3, true, false), 295);
    }
}
