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
