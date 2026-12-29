use super::*;
use crate::transit::matrix::{Query, Scratch, TransitParams};
use crate::{build_from_bytes, setup_fare_structure, BuildOptions, Network, RouteError};
use std::cell::Cell;

thread_local! {
    pub(super) static PLANS: Cell<usize> = const { Cell::new(0) };
    pub(super) static FAST: Cell<usize> = const { Cell::new(0) };
}

fn graph(feed: &[u8]) -> Network {
    build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[("city.zip", feed)],
        &BuildOptions::default(),
    )
    .unwrap()
}

fn params(net: &Network) -> TransitParams {
    TransitParams {
        date: 20260715,
        departure_time: 28_500,
        time_window: 2,
        draws_per_minute: 3,
        max_walk_time: 5,
        max_trip_duration: 60,
        seed: Some(1729),
        n_threads: 1,
        fare_structure: Some(Arc::new(
            setup_fare_structure(net, 2.50, "GENERIC").unwrap(),
        )),
        ..TransitParams::default()
    }
}

#[test]
fn build_one_timetable_and_draw_plan_for_all_fare_caps_and_origins() {
    for feed in [
        include_bytes!("../../../../../tests/fixtures/fixture.zip").as_slice(),
        include_bytes!("../../../../../tests/fixtures/headways.zip").as_slice(),
    ] {
        let net = graph(feed);
        let (layer, data) = net.transit_parts().unwrap();
        let mut p = params(&net);
        for priced in [true, false] {
            if !priced {
                p.fare_structure = None;
            }
            PLANS.set(0);
            FAST.set(0);
            let dest = [(38.91, -77.03)];
            let query = Query::new(net.street(), layer, data, &dest, &p).unwrap();
            let mut work = Scratch::default();
            for cap in [249, 250, 500] {
                for origin in [(38.9, -77.05), (38.905, -77.04)] {
                    let mut draws = 0;
                    let reached = query
                        .route_origin_fare(origin, &mut work, cap, |_, times| {
                            draws = times.len();
                        })
                        .unwrap();
                    assert!(reached);
                    assert_eq!(
                        draws,
                        if priced || layer.has_frequencies {
                            6
                        } else {
                            2
                        }
                    );
                }
            }
            assert_eq!((FAST.get(), PLANS.get()), (usize::from(!priced), 1));
        }
    }
}

#[test]
fn fare_preparation_preserves_inactive_headway_and_selected_schedule_checks() {
    for frequency in [true, false] {
        let net = if frequency {
            graph(include_bytes!("../../../../../tests/fixtures/headways.zip"))
        } else {
            graph(include_bytes!("../../../../../tests/fixtures/fixture.zip"))
        };
        let (layer, data) = net.transit_parts().unwrap();
        let mut broken = layer.clone();
        let mut p = params(&net);
        let expected = if frequency {
            // The seeded draw order includes even excluded frequency entries.
            p.transit_modes = vec![TransitMode::Ferry];
            broken
                .patterns
                .iter_mut()
                .flat_map(|pat| pat.trips.iter_mut())
                .find(|trip| trip.is_frequency())
                .unwrap()
                .frequencies[0]
                .headway = 0;
            "headway_secs of 0"
        } else {
            broken.patterns[0].trips[0].times = EventTimes::default();
            "has 0 times for"
        };
        let mut errors = Vec::new();
        for priced in [true, false] {
            if !priced {
                p.fare_structure = None;
            }
            let err = Query::new(net.street(), &broken, data, &[], &p)
                .err()
                .unwrap();
            let RouteError::Invalid(message) = err else {
                panic!("expected invalid timetable")
            };
            assert!(message.contains(expected), "{message}");
            errors.push(message);
            if !frequency {
                let mut other = p.clone();
                other.transit_modes = vec![TransitMode::Ferry];
                assert!(Query::new(net.street(), &broken, data, &[], &other).is_ok());
            }
        }
        assert_eq!(errors[0], errors[1]);
    }
}

#[test]
fn scheduled_graphs_need_no_frequency_slots() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/fixture.zip"));
    let (layer, _) = net.transit_parts().unwrap();
    let active = vec![true; layer.services.len()];
    let allowed = vec![true; layer.patterns.len()];
    assert!(!layer.has_frequencies);
    assert!(!allowed.is_empty());
    let mut table = Filtered::new(layer, &active, &allowed).unwrap();
    table.restrict_window(layer, 28500, 5, 3600);
    assert!(table.draw_plan.starts.is_empty());
    assert!(table.draw_plan.headways.is_empty());
    assert!(table.groups.is_empty());
}
