//! Compare optimized scheduled boarding against the literal scan.
use super::super::tests::{calculator, graph, request};
use super::super::{Bags, McRaptor, Schedules, Service, UNREACHED};
use crate::transit::events::EventTimes;
use crate::transit::layer::TransitLayer;
use crate::{CancelToken, Network};

fn check(net: &Network, layer: &TransitLayer, active: Vec<bool>) -> usize {
    let (_, data) = net.transit_parts().unwrap();
    let allowed = vec![true; layer.patterns.len()];
    let token = CancelToken::new();
    let make = || Schedules::new(layer, allowed.clone(), active.clone(), &token).unwrap();
    let fast = make();
    let mut scan = make();
    let mut count = 0;
    for table in &mut scan.tables {
        if matches!(table, Service::Scheduled(_)) {
            *table = Service::Direct;
            count += 1;
        }
    }
    assert!(count > 0);
    let access = (0..layer.stop_ids.len())
        .map(|i| (i as u32, (i as i32 * 19) % 120))
        .collect::<Vec<_>>();
    let mut reached = 0;
    let mut reused = Bags::default();
    for transfers in [false, true] {
        let calc = calculator(layer, 2.50, transfers);
        for limit in [249, 250, 499, 500] {
            for (seed, stops) in [(1, &access[..]), (7, &access[..1]), (1729, &access[1..])] {
                let req = request(seed, limit);
                let run = |schedules: &Schedules, bags: &mut Bags| {
                    let mut search =
                        McRaptor::new(layer, &data.transfers, schedules, &req, &calc, bags);
                    let mut rows = Vec::new();
                    let result =
                        search.route(stops, &token, |i, times| rows.push((i, times.to_vec())));
                    (result, rows)
                };
                let expected = run(&scan, &mut Bags::default());
                assert_eq!(expected.0, Ok(()));
                assert_eq!(expected.1.len(), req.monte_carlo_draws as usize);
                assert_eq!(run(&fast, &mut reused), expected);
                reached += expected
                    .1
                    .iter()
                    .flat_map(|(_, row)| row)
                    .filter(|&&t| t != UNREACHED)
                    .count();
            }
        }
    }
    reached
}

#[test]
fn scheduled_draws_match_literal_boarding_across_graphs() {
    for feed in [
        &include_bytes!("../../../../../../tests/fixtures/fixture.zip")[..],
        &include_bytes!("../../../../../../tests/fixtures/loop.zip")[..],
        &include_bytes!("../../../../../../tests/fixtures/evidence.zip")[..],
        &include_bytes!("../../../../../../tests/fixtures/route_ties.zip")[..],
    ] {
        let net = graph(feed);
        let (layer, _) = net.transit_parts().unwrap();
        assert!(check(&net, layer, vec![true; layer.services.len()]) > 0);
        assert_eq!(check(&net, layer, vec![false; layer.services.len()]), 0);
    }
}

#[test]
fn late_overtaking_and_skipped_calls_keep_original_trip_order() {
    let net = graph(include_bytes!(
        "../../../../../../tests/fixtures/evidence.zip"
    ));
    let (base, _) = net.transit_parts().unwrap();
    let mut layer = base.clone();
    let id = layer
        .patterns
        .iter()
        .position(|p| p.stops.len() == 3 && p.pickups[0] && p.pickups[1] && p.dropoffs[2])
        .unwrap();
    for reverse in [false, true] {
        let p = &mut layer.patterns[id];
        let first = p.trips[0].clone();
        p.trips.clear();
        // Groups of three have tied departures. Only the middle stop can
        // change departure order. Arrival and departure differ at that stop.
        for i in 0..73 {
            let t = 28_500 + 60 * (i / 3);
            let mut trip = first.clone();
            let dwell = if reverse && i % 4 == 0 { 92 } else { 1 };
            trip.times =
                EventTimes::new(vec![t, t + 90, t + 300], vec![t, t + 90 + dwell, t + 300]);
            trip.service = (i % 2) as u32;
            p.trips.push(trip);
        }
        let mut active = vec![true; layer.services.len().max(2)];
        assert!(check(&net, &layer, active.clone()) > 0);
        active[1] = false;
        assert!(check(&net, &layer, active) > 0);
        layer.patterns[id].pickups = vec![false, true, false].into();
        assert!(check(&net, &layer, vec![true; layer.services.len().max(2)]) > 0);
        layer.patterns[id].pickups = base.patterns[id].pickups.clone();
    }
}

/// A second rider would offer the same fare on the same vehicle, but
/// the first rider's earlier clock makes only the first offer valid.
#[test]
fn a_dominated_rider_still_reports_an_invalid_arrival() {
    let net = graph(include_bytes!(
        "../../../../../../tests/fixtures/evidence.zip"
    ));
    let (base, data) = net.transit_parts().unwrap();
    let id = base
        .patterns
        .iter()
        .position(|p| p.stops.len() == 3 && p.pickups[0] && p.pickups[1] && p.dropoffs[2])
        .unwrap();
    for later_decrease in [false, true] {
        let mut layer = base.clone();
        let p = &mut layer.patterns[id];
        let access = [(p.stops[0], 0), (p.stops[1], 500)];
        let mut times = vec![28_700, 29_500, 28_800];
        if later_decrease {
            p.stops = vec![p.stops[0], p.stops[1], p.stops[2], p.stops[2]].into();
            times.insert(2, 30_000);
        }
        let mut pickups = vec![false; times.len()];
        pickups[..2].fill(true);
        p.dropoffs = pickups.iter().map(|b| !b).collect();
        p.pickups = pickups.into();
        let mut trip = p.trips[0].clone();
        trip.times = EventTimes::new(times.clone(), times);
        p.trips.clear();
        p.trips.push(trip);

        let cancel = CancelToken::new();
        let mut allowed = vec![false; layer.patterns.len()];
        allowed[id] = true;
        let mut schedules =
            Schedules::new(&layer, allowed, vec![true; layer.services.len()], &cancel).unwrap();
        assert!(matches!(schedules.tables[id], Service::Scheduled(_)));
        let calc = calculator(&layer, 2.50, false);
        let mut req = request(1, 250);
        req.max_rides = 1;
        let run = |tables: &Schedules, stops: &[(u32, i32)]| {
            let mut bags = Bags::default();
            let mut search = McRaptor::new(&layer, &data.transfers, tables, &req, &calc, &mut bags);
            search.route(stops, &cancel, |_, _| {})
        };
        assert_eq!(run(&schedules, &access[..1]), Ok(()));
        let fast = run(&schedules, &access);
        schedules.tables[id] = Service::Direct;
        let reference = run(&schedules, &access);
        assert!(
            matches!(&reference, Err(crate::RouteError::Invalid(message)) if message.contains("earlier"))
        );
        assert_eq!(fast, reference);
    }
}

#[test]
fn reboarding_replaces_only_the_same_state_and_can_stop() {
    use super::{Rider, RECORDS_PER_CHECK};
    use crate::fares::FareBounds;

    let first = Rider {
        state: 5,
        prior_time: 41,
        rank: 1,
        board_time: 110,
        at_last_visit: false,
        shadowed: false,
        memo: Some((
            FareBounds {
                paid: 250,
                value: 0,
                number: 0,
                expiration: 0,
            },
            Default::default(),
        )),
    };
    let mut riders = vec![first; RECORDS_PER_CHECK * 2 + 1];
    riders[1].state = 7;
    let token = CancelToken::new();
    Rider::reboard(&mut riders, 5, 2, 220, &token).unwrap();
    for rider in &riders {
        let expected = if rider.state == 5 {
            (2, 220, true)
        } else {
            (1, 110, false)
        };
        assert_eq!(
            (rider.rank, rider.board_time, rider.memo.is_none()),
            expected
        );
        assert_eq!(rider.prior_time, 41);
    }
    token.cancel();
    assert_eq!(
        Rider::reboard(&mut riders, 5, 3, 330, &token),
        Err(crate::RouteError::Cancelled)
    );
    assert_eq!(riders.last().unwrap().rank, 2);
}
