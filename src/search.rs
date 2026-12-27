//! Detailed journeys over the same street and timetable data as the matrices.
//!
//! The search optimizes arrival time alone. Scheduled rides keep the engine's
//! boarding margin. Headway-based rides without a timetable use expected waits,
//! never a seeded sample from the percentile matrix.

use crate::RouteRequest;
use viafold_kernel::{
    Criterion, Itinerary, Network, TransitMode, TripOptionsParams, trip_options, validate_date,
};

/// Route one ordered pair of (latitude, longitude) points. All clocks are
/// integer seconds on one GTFS service day. Adjacent calendars and civil
/// time changes are outside this model.
pub(crate) fn search(
    net: &Network,
    origin: (f64, f64),
    destination: (f64, f64),
    q: &RouteRequest,
    allow_estimates: bool,
) -> Result<Option<Itinerary>, String> {
    let (date, at, arrive_by, limits) = (q.date, q.at_s, q.arrive_by, &q.limits);
    validate_date(date).map_err(|e| e.to_string())?;
    let (start, deadline) = window(at, arrive_by, limits.trip_minutes)?;
    let mut p = TripOptionsParams::default();
    p.date = date;
    p.timing = q.policy.timing(allow_estimates);
    p.n_threads = 1; // One pair. More worker threads cannot help this query.
    p.max_walk_time = limits
        .walk_minutes
        .try_into()
        .map_err(|_| "invalid walk limit")?;
    p.walk_speed = limits.walk_kmh;
    p.max_rides = limits.rides as usize;
    // Peabiru uses a strict cutoff at intermediate stops. Widen it by
    // one minute so a zero-egress arrival at the inclusive deadline survives.
    // The checks below enforce the actual limit to the second.
    p.max_trip_duration = (deadline - start) / 60 + 1;
    p.criteria = vec![Criterion::Time];
    if net.transit().is_some() {
        p.transit_modes = TransitMode::ALL.to_vec();
    }

    p.departure_time = start;
    p.time_window = 1;
    p.arrive_by_s = arrive_by.then_some(deadline);
    p.itineraries = true;
    p.max_options = 1;
    let best = trip_options(net, &[origin], &[destination], &p)
        .map_err(|e| e.to_string())?
        .pop()
        .ok_or("missing result for requested pair")?
        .into_iter()
        .filter(|o| o.arrival_s <= deadline)
        .min_by_key(|o| o.arrival_s);
    let Some(best) = best else {
        return Ok(None);
    };
    let departure = best.departure_s;
    if departure < start || (!arrive_by && departure != start) {
        return Err("result departure outside the query window".into());
    }
    let trip = best
        .itinerary
        .ok_or("could not reconstruct the fastest journey")?;
    let mut elapsed = 0_i64;
    let mut rides = 0;
    for leg in &trip.legs {
        if leg.wait_s < 0 || leg.duration_s < 0 {
            return Err("negative wait or leg duration".into());
        }
        if leg.mode == "WALK" {
            // The final off-street connector can add time after street routing.
            if i64::from(leg.duration_s) > i64::from(limits.walk_minutes) * 60 {
                return Err("reconstructed walk exceeds the requested limit".into());
            }
        } else {
            rides += 1;
        }
        elapsed += i64::from(leg.wait_s) + i64::from(leg.duration_s);
    }
    if trip.legs.is_empty()
        || rides > limits.rides
        || trip.departure_s != departure
        || elapsed != i64::from(trip.total_duration_s)
        || elapsed + i64::from(departure) != i64::from(best.arrival_s)
    {
        return Err("inconsistent journey reconstruction".into());
    }
    Ok(Some(trip))
}

fn window(at: u32, arrive_by: bool, minutes: u32) -> Result<(i32, i32), String> {
    if at >= 86_400 || !(1..=240).contains(&minutes) {
        return Err("invalid service-day clock or journey horizon".into());
    }
    let at = at as i32;
    let horizon = minutes as i32 * 60;
    let (start, end) = if arrive_by {
        (at - horizon, at)
    } else {
        (at, at + horizon)
    };
    if start < 0 || end >= 86_400 {
        return Err("journey window crosses midnight".into());
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_windows_stay_on_the_requested_service_day() {
        assert_eq!(window(0, false, 1), Ok((0, 60)));
        assert_eq!(window(60, true, 1), Ok((0, 60)));
        assert_eq!(window(86_399, true, 1), Ok((86_339, 86_399)));
        assert!(window(59, true, 1).is_err());
        assert!(window(86_340, false, 1).is_err());
        assert!(window(86_400, true, 1).is_err());
    }
}
