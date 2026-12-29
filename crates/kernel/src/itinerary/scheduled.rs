// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Pair planning for street-only calls and plain scheduled networks.
//! Neither scheduled adapter can keep separate labels for incoming
//! vehicles with different transfer permissions. Select the passenger
//! search before building these tables if the graph needs those labels.
use super::{direct_trip, finish, transit, via, Itinerary, ItineraryNotes, ItineraryParams, Trip};
use crate::street::{Mode, StreetNetwork};
use crate::transit::matrix::TransitData;
use crate::{RouteError, TransitLayer};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn plan_pairs(
    net: &StreetNetwork,
    transit: Option<(&TransitLayer, &TransitData)>,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    p: &ItineraryParams,
) -> Result<(Vec<Vec<Itinerary>>, ItineraryNotes), RouteError> {
    // the fare structure is read in as soon as it is given (for the
    // network's routes, whatever the modes)
    let calc = match (&p.fare_structure, transit) {
        (Some(fs), Some((layer, _))) => Some(crate::fares::FareCalculator::new(fs, layer)?),
        (Some(fs), None) => {
            fs.validate()?;
            None
        }
        _ => None,
    };
    // the scenario's network for every street leg (TripPlanner routes on
    // getTransportNetwork(), the scenario copy)
    let by_car = p.mode == Mode::Car || (!p.transit_modes.is_empty() && p.egress_mode == Mode::Car);
    let scen = crate::street::scenario::scenario_network(net, &p.scenario, by_car)?;
    let net = scen.as_ref().unwrap_or(net);
    let planner = if p.transit_modes.is_empty() {
        None
    } else {
        let Some((layer, data)) = transit else {
            return Err(RouteError::Invalid(
                "public transport itineraries need the network's transit layer".into(),
            ));
        };
        Some(transit::Planner::new(
            net,
            layer,
            data,
            p,
            calc.as_ref(),
            transit::Adapter::Scheduled,
        )?)
    };
    let n = origins.len();
    let next = AtomicUsize::new(0);
    let threads = crate::street::router::worker_threads(p.n_threads, n);
    let cancel = &p.cancel;
    // a car egress search runs backwards, which in R5 reverses the via
    // edges of turn restrictions in place (see `via`)
    let free = !p.transit_modes.is_empty() && p.egress_mode == Mode::Car;
    type Chunk = Result<Vec<(usize, (Vec<Itinerary>, bool), bool)>, RouteError>;
    let chunks: Vec<Chunk> = crate::sys::scoped(0..threads, |_| {
        let mut out = Vec::new();
        let mut scratch = Vec::new();
        while !cancel.is_cancelled() {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                break;
            }
            let (its, depends) = via::settle(free, |via| {
                let trips = plan(
                    net,
                    planner.as_ref(),
                    p,
                    origins[i],
                    destinations[i],
                    &mut scratch,
                    via,
                )?;
                Ok((finish(i, trips), via.mcraptor_fallback))
            })?;
            out.push((i, its, depends));
        }
        Ok(out)
    });
    cancel.check()?;
    let mut slots: Vec<Option<Vec<Itinerary>>> = (0..n).map(|_| None).collect();
    let mut dependent = Vec::new();
    let mut fallbacks = Vec::new();
    for chunk in chunks {
        for (i, (v, fell_back), depends) in chunk? {
            slots[i] = Some(v);
            if depends {
                dependent.push(i);
            }
            if fell_back {
                fallbacks.push(i);
            }
        }
    }
    dependent.sort_unstable();
    fallbacks.sort_unstable();
    let its = slots
        .into_iter()
        .map(|s| s.expect("every pair is planned"))
        .collect();
    let notes = ItineraryNotes {
        history_dependent: dependent,
        mcraptor_fallbacks: fallbacks,
        ..ItineraryNotes::default()
    };
    Ok((its, notes))
}

/// `TripPlanner.plan()` for one pair.
fn plan(
    net: &StreetNetwork,
    planner: Option<&transit::Planner>,
    p: &ItineraryParams,
    o: (f64, f64),
    d: (f64, f64),
    scratch: &mut Vec<u32>,
    via: &mut via::ViaOrders,
) -> Result<Vec<Trip>, RouteError> {
    // a missing coordinate reaches R5 as NaN: no street is found
    if ![o.0, o.1, d.0, d.1].iter().all(|v| v.is_finite()) {
        return Ok(Vec::new());
    }
    let mut trips = Vec::new();
    let direct = direct_trip(net, p, o, d, scratch, via, p.direct_limit_s(None));
    if let Some(planner) = planner {
        if !planner.uses_range_raptor() {
            return planner.mc_plan(o, d, direct, planner.fares.as_ref(), scratch, via);
        }
        match planner.fastest_trip(o, d, scratch, via) {
            Ok(t) => {
                trips.extend(direct);
                trips.extend(t);
            }
            // the pair is planned again with McRAPTOR, from the direct trip
            // on (which the egress search may have changed, see `via`)
            Err(e) if transit::is_fallback(&e) => {
                via.mcraptor_fallback = true;
                let direct = direct_trip(net, p, o, d, scratch, via, p.direct_limit_s(None));
                return planner.mc_plan(o, d, direct, None, scratch, via);
            }
            Err(e) => return Err(e),
        }
    } else {
        trips.extend(direct);
    }
    let limit = p.trip_limit_min() * 60;
    trips.retain(|t| t.sort_duration <= limit);
    // sorted direct first, then by legs and duration (stable); with
    // shortest_path only the first of the fastest is kept
    trips.sort_by_key(|t| (i32::from(!t.direct), t.sort_legs, t.sort_duration));
    if p.shortest_path {
        if let Some(best) = trips.iter().map(|t| t.sort_duration).min() {
            let k = trips
                .iter()
                .position(|t| t.sort_duration == best)
                .expect("min");
            let t = trips.swap_remove(k);
            trips = vec![t];
        }
    }
    // with a fare structure the fare columns are reported, 0 for a trip
    // without public transport
    if p.fare_structure.is_some() {
        for t in &mut trips {
            t.fares.get_or_insert_with(|| (0, vec![0; t.legs.len()]));
        }
    }
    Ok(trips)
}
