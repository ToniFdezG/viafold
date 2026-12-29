//! Detailed journeys over the same street and timetable data as the matrices.
//!
//! A fastest trip can break ties by boardings and time on foot.
//! Scheduled rides keep the specified boarding margin. Unscheduled
//! rides use the requested wait policy. The percentile matrix samples
//! headways separately.

use crate::{Limits, RouteRequest, TravelMode};
use viafold_kernel::{Criterion, Itinerary, TripOptionsParams, trip_options, validate_date};

/// One pair of projected locations on the same calendar view. The
/// timetable, route mask and endpoint evidence stay fixed for a range.
pub(crate) struct Pair<'a> {
    pub(crate) view: crate::calendar::View<'a>,
    pub(crate) origin: (f64, f64),
    pub(crate) destination: (f64, f64),
    pub(crate) snaps: [crate::Projection; 2],
}

impl crate::Engine {
    pub(crate) fn prepare_pair<'a>(
        &'a self,
        q: &RouteRequest,
        through: u32,
        cancel: &crate::CancelToken,
    ) -> Result<Option<Pair<'a>>, String> {
        q.mode.check(&q.limits)?;
        q.policy.check_walk(&self.network, q.mode)?;
        let view = self.view(q.mode, q.date, &q.limits, through, cancel)?;
        let origin = crate::location(&q.origin)?;
        let destination = crate::location(&q.destination)?;
        let projections = self.timed_projections(
            &[origin, destination],
            q.mode,
            q.limits.walk_kmh,
            q.policy.walk_intersections,
        )?;
        crate::checkpoint(cancel)?;
        let [Some(a), Some(b)] = projections.as_slice() else {
            return Ok(None);
        };
        if q.limits
            .max_snap_m
            .is_some_and(|max| a.gap_m > max || b.gap_m > max)
        {
            return Ok(None);
        }
        Ok(Some(Pair {
            view,
            origin,
            destination,
            snaps: [*a, *b],
        }))
    }
}

/// Keep paired clocks and detailed searches on the same boarding,
/// walking, mode and horizon policy.
pub(crate) fn parameters(
    q: &RouteRequest,
    allow_estimates: bool,
    max_options: usize,
) -> Result<(TripOptionsParams, i32), String> {
    let (date, at, arrive_by, limits) = (q.date, q.at_s, q.arrive_by, &q.limits);
    validate_date(date).map_err(|e| e.to_string())?;
    let (start, deadline) = window(at, arrive_by, limits)?;
    let mut p = TripOptionsParams::default();
    p.date = date;
    p.mode = q.mode.street();
    p.max_car_time = limits.trip_minutes as i32;
    p.max_bike_time = limits.trip_minutes as i32;
    p.bike_speed = limits.bike_kmh;
    p.max_lts = limits.bike_max_lts.into();
    p.timing = q.policy.timing(allow_estimates);
    p.n_threads = 1;
    p.max_walk_time = limits
        .walk_minutes
        .try_into()
        .map_err(|_| "invalid walk limit")?;
    p.walk_speed = limits.walk_kmh;
    p.max_rides = limits.rides as usize;
    // The kernel uses a strict cutoff at intermediate stops. Widen it by
    // one minute so a zero-egress arrival at the inclusive deadline survives.
    // The checks below enforce the actual limit to the second.
    p.max_trip_duration = (deadline - start) / 60 + 1;
    p.criteria = if max_options == 1 {
        vec![Criterion::Time]
    } else {
        vec![Criterion::Time, Criterion::Transfers, Criterion::Walk]
    };
    p.time_resolution = 1;
    p.walk_resolution = 1;
    if q.mode == TravelMode::Transit {
        p.transit_modes = limits.services()?;
    }

    p.departure_time = start;
    p.time_window = 1;
    p.arrive_by_s = arrive_by.then_some(deadline);
    p.itineraries = true;
    p.max_options = max_options;
    Ok((p, deadline))
}

/// Route one ordered pair of (latitude, longitude) points. All clocks are
/// integer seconds on the query clock. Project adjacent service dates
/// onto that axis before entering the search.
pub(crate) fn search(
    pair: &Pair<'_>,
    q: &RouteRequest,
    allow_estimates: bool,
    max_options: usize,
    cancel: &crate::CancelToken,
) -> Result<Vec<Itinerary>, String> {
    crate::checkpoint(cancel)?;
    let (p, deadline) = parameters(q, allow_estimates, max_options)?;
    reconstruct(pair, &q.limits, p, deadline, cancel)
}

/// Replay an already selected departure without repeating the deadline
/// search. Retain the original upper clock, even near the service-day end.
pub(crate) fn replay(
    pair: &Pair<'_>,
    q: &RouteRequest,
    departure: i32,
    cancel: &crate::CancelToken,
) -> Result<Itinerary, String> {
    let (mut p, deadline) = parameters(q, q.allow_estimates, 1)?;
    if !(p.departure_time..=deadline).contains(&departure)
        || (!q.arrive_by && p.departure_time != departure)
    {
        return Err("selected departure outside the sampled window".into());
    }
    p.departure_time = departure;
    p.arrive_by_s = None;
    reconstruct(pair, &q.limits, p, deadline, cancel)?
        .pop()
        .ok_or_else(|| "selected departure could not be replayed".into())
}

fn reconstruct(
    pair: &Pair<'_>,
    limits: &Limits,
    mut p: TripOptionsParams,
    deadline: i32,
    cancel: &crate::CancelToken,
) -> Result<Vec<Itinerary>, String> {
    p.routes = pair.view.routes.clone();
    p.cancel = cancel.clone();
    let start = p.departure_time;
    let arrive_by = p.arrive_by_s.is_some();
    let choices = trip_options(&pair.view, &[pair.origin], &[pair.destination], &p)
        .map_err(|e| e.to_string())?
        .pop()
        .ok_or("missing result for requested pair")?
        .into_iter()
        .filter(|o| o.arrival_s <= deadline);
    let mut list = Vec::new();
    for best in choices {
        let departure = best.departure_s;
        if departure < start || (!arrive_by && departure != start) {
            return Err("result departure outside the query window".into());
        }
        let trip = best
            .itinerary
            .ok_or("could not reconstruct the fastest journey")?;
        let mut elapsed = 0_i64;
        let mut rides = 0;
        let direct = trip.legs.len() == 1 && trip.legs[0].mode == "WALK";
        let walk_s = limits.walk_minutes * 60;
        let walk_s = if direct {
            p.timing.direct_walk_s.unwrap_or(walk_s)
        } else {
            walk_s
        };
        for leg in &trip.legs {
            if leg.wait_s < 0 || leg.duration_s < 0 {
                return Err("negative wait or leg duration".into());
            }
            if leg.mode == "WALK" {
                // The final off-street connector can add time after street routing.
                if i64::from(leg.duration_s) > i64::from(walk_s) {
                    return Err("reconstructed walk exceeds the requested limit".into());
                }
            } else if leg.pattern.is_some() && !leg.stay_seated {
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
        list.push(trip);
    }
    Ok(list)
}

pub(crate) fn window(at: u32, arrive_by: bool, limits: &Limits) -> Result<(i32, i32), String> {
    let minutes = limits.trip_minutes;
    if at >= limits.clock_end() || !(1..=240).contains(&minutes) {
        return Err("invalid service-day clock or journey horizon".into());
    }
    let at = at as i32;
    let horizon = minutes as i32 * 60;
    let (start, end) = if arrive_by {
        (at - horizon, at)
    } else {
        (at, at + horizon)
    };
    if start < 0 || end >= limits.clock_end() as i32 {
        return Err("journey window exceeds the configured service clock".into());
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_windows_stay_on_the_requested_service_day() {
        let window = |at, back, minutes| {
            super::window(
                at,
                back,
                &Limits {
                    trip_minutes: minutes,
                    ..Default::default()
                },
            )
        };
        assert_eq!(window(0, false, 1), Ok((0, 60)));
        assert_eq!(window(60, true, 1), Ok((0, 60)));
        assert_eq!(window(86_399, true, 1), Ok((86_339, 86_399)));
        assert!(window(59, true, 1).is_err());
        assert!(window(86_340, false, 1).is_err());
        assert!(window(86_400, true, 1).is_err());
    }
}
