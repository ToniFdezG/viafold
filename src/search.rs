//! Detailed journeys over the same street and timetable data as the matrices.
//!
//! The search optimizes arrival time alone. Scheduled rides keep the engine's
//! boarding margin. Headway-based rides without a timetable use expected waits,
//! never a seeded sample from the percentile matrix.

use crate::Limits;
use viafold_kernel::{
    Criterion, Itinerary, Network, TransitMode, TripOption, TripOptionsParams, trip_options,
    validate_date,
};

/// Route one ordered pair of (latitude, longitude) points. All clocks are
/// integer seconds on one GTFS service day. Adjacent calendars and civil
/// time changes are outside this model.
pub(crate) fn search(
    net: &Network,
    origin: (f64, f64),
    destination: (f64, f64),
    date: u32,
    at: u32,
    arrive_by: bool,
    limits: &Limits,
) -> Result<Option<Itinerary>, String> {
    validate_date(date).map_err(|e| e.to_string())?;
    let (start, deadline) = window(at, arrive_by, limits.trip_minutes)?;
    let mut p = TripOptionsParams::default();
    p.date = date;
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

    let mut query = |departure, minutes, detail| {
        p.departure_time = departure;
        p.time_window = minutes;
        p.itineraries = detail;
        trip_options(net, &[origin], &[destination], &p)
            .map_err(|e| e.to_string())?
            .pop()
            .ok_or_else(|| "missing result for requested pair".to_owned())
    };

    let best = best_trip(start, deadline, arrive_by, &mut query)?;
    let Some((departure, best)) = best else {
        return Ok(None);
    };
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

/// Find the latest feasible second under Peabiru's FIFO earliest-arrival model.
/// The interval starts exactly one trip budget before the deadline. Anywhere
/// in this interval an earlier departure can board a later departure's rides
/// without exceeding that budget, so feasible departures form a prefix.
/// This argument would not hold with a separate cap on waiting time.
fn best_trip(
    start: i32,
    deadline: i32,
    arrive_by: bool,
    mut query: impl FnMut(i32, i32, bool) -> Result<Vec<TripOption>, String>,
) -> Result<Option<(i32, TripOption)>, String> {
    let low = if arrive_by {
        // Reuse street searches and lower bounds across the minute grid.
        // The representative of a merged option need not be its latest ride.
        let options = query(start, (deadline - start) / 60 + 1, false)?;
        let last = options
            .iter()
            .flat_map(|o| o.departures.iter().zip(&o.totals_s))
            .filter_map(|(&d, &t)| (d + t <= deadline).then_some(d))
            .max();
        let Some(last) = last else { return Ok(None) };
        last
    } else {
        start
    };
    let mut probe = |d| {
        Ok(query(d, 1, true)?
            .into_iter()
            .filter(|o| o.arrival_s <= deadline)
            .min_by_key(|o| o.arrival_s))
    };
    let first = probe(low)?;
    if !arrive_by {
        return Ok(first.map(|trip| (low, trip)));
    }
    let first = first.ok_or("arrival search failed forward replay")?;
    // A scheduled vehicle boards strictly more than 60 s after reaching
    // its stop. For a direct walk or an expected wait, try arrival slack.
    // These are hints only. An alternative may become faster after low.
    let wait = first
        .itinerary
        .as_ref()
        .and_then(|it| it.legs.iter().find(|leg| leg.pattern.is_some()))
        .filter(|leg| !leg.expected_wait)
        .map(|leg| leg.wait_s);
    let offset = wait.map_or(deadline - first.arrival_s, |s| s.saturating_sub(61));
    refine(low, deadline, first, offset, probe).map(Some)
}

/// Retain the best actual itinerary. Check the predicted cutoff and its
/// successor, then bisect any unresolved interval. Never shift leg times.
fn refine<T>(
    mut low: i32,
    deadline: i32,
    mut best: T,
    offset: i32,
    mut probe: impl FnMut(i32) -> Result<Option<T>, String>,
) -> Result<(i32, T), String> {
    let mut high = (low + 59).min(deadline);
    let guess = low + offset.clamp(0, high - low);
    let mut hints = [guess, guess + 1].into_iter();
    while low < high {
        let d = hints
            .find(|&d| low < d && d <= high)
            .unwrap_or(low + (high - low + 1) / 2);
        if let Some(trip) = probe(d)? {
            low = d;
            best = trip;
        } else {
            high = d - 1;
        }
    }
    Ok((low, best))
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

    #[test]
    fn direct_walk_checks_arrival_slack_and_its_successor() {
        let deadline = 1_123;
        let walk = 103;
        let low = 1_003;
        let mut probes = vec![];
        let found = refine(low, deadline, low + walk, deadline - low - walk, |d| {
            probes.push(d);
            Ok((d + walk <= deadline).then_some(d + walk))
        });
        assert_eq!(found, Ok((1_020, deadline)));
        assert_eq!(probes, [1_020, 1_021]);
    }

    #[test]
    fn wrong_estimates_still_recover_every_cutoff_and_its_witness() {
        for offset in 0..60 {
            for hint in -1..=60 {
                let last = 1_003 + offset;
                let mut probes = 0;
                let found = refine(1_003, 1_063, 1_003, hint, |d| {
                    probes += 1;
                    Ok((d <= last).then_some(d))
                });
                assert_eq!(found, Ok((last, last)));
                assert!(probes <= 8);
            }
        }
        assert_eq!(refine(61, 61, (), 0, |_| unreachable!()), Ok((61, ())));
        assert!(refine(1, 61, (), 3, |_| Err("probe error".into())).is_err());
    }
}
