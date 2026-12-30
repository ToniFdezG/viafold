use super::*;
use crate::transit::events::EventTimes;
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
fn blocked_random_offsets_keep_the_scalar_sequence_across_draws() {
    let count = RECORDS_PER_CHECK * 3 + 17;
    let plan = Arc::new(DrawPlan {
        starts: vec![vec![0]],
        headways: (0..count).map(|i| (i % 59 + 1) as i32).collect(),
    });
    let mut draws = Offsets::with_plan(plan.clone(), MersenneTwister::from_long(1729));
    let mut scalar = MersenneTwister::from_long(1729);
    for _ in 0..4 {
        draws.randomize(&CancelToken::new()).unwrap();
        for (i, &h) in plan.headways.iter().enumerate() {
            assert_eq!(draws.get(0, 0, i), scalar.next_int(h));
        }
    }
    let stopped = CancelToken::new();
    stopped.cancel();
    assert_eq!(draws.randomize(&stopped), Err(RouteError::Cancelled));
    assert!(draws.offsets.is_empty());
}

#[test]
fn cancelled_matrix_skips_both_timetables_and_the_draw_plan() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/headways.zip"));
    let (layer, data) = net.transit_parts().unwrap();
    let mut p = params(&net);
    p.cancel.cancel();
    for priced in [true, false] {
        if !priced {
            p.fare_structure = None;
        }
        PLANS.set(0);
        FAST.set(0);
        let result = Query::new(net.street(), layer, data, &[(38.91, -77.03)], &p);
        assert!(matches!(result, Err(RouteError::Cancelled)));
        assert_eq!((FAST.get(), PLANS.get()), (0, 0));
    }
}

#[test]
fn a_cancelled_window_cannot_change_the_selection_at_entry() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/headways.zip"));
    let (layer, _) = net.transit_parts().unwrap();
    let active = vec![true; layer.services.len()];
    let allowed = vec![true; layer.patterns.len()];
    let ready = CancelToken::new();
    let mut table = Filtered::new(layer, &active, &allowed, &ready).unwrap();
    table
        .restrict_window(layer, 28_500, 60, 3600, &ready)
        .unwrap();
    assert!(!table.selected.is_empty());
    let saved = table.selected.clone();
    let stopped = CancelToken::new();
    stopped.cancel();
    assert_eq!(
        table.restrict_window(layer, 100_000, 1, 1200, &stopped),
        Err(RouteError::Cancelled)
    );
    assert_eq!(saved, table.selected);
    assert!(matches!(
        DrawPlan::new(layer, &stopped),
        Err(RouteError::Cancelled)
    ));
    assert!(matches!(
        Filtered::new(layer, &active, &allowed, &stopped),
        Err(RouteError::Cancelled)
    ));
    assert!(matches!(
        crate::transit::mcraptor::Schedules::new(layer, allowed.clone(), active.clone(), &stopped),
        Err(RouteError::Cancelled)
    ));
    assert_eq!(
        super::check_mc_timetable(layer, &active, &allowed, &stopped),
        Err(RouteError::Cancelled)
    );
    table
        .restrict_window(layer, 100_000, 1, 1200, &ready)
        .unwrap();
    assert!(table.selected.is_empty());
    table
        .restrict_window(layer, 28_500, 60, 3600, &ready)
        .unwrap();
    assert_eq!(saved, table.selected);
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn interrupted_and_live_readers_share_only_complete_calendar_data() {
    use crate::transit::matrix::TransitBatch;
    let reference = graph(include_bytes!("../../../../../tests/fixtures/headways.zip"));
    let saved = reference.to_bytes();
    let shared = Network::from_bytes(&saved).unwrap();
    let points = [(38.9, -77.05), (38.91, -77.03), (0., 0.)];
    let times = [28_500, 28_800, 28_500];
    let policy = |net: &Network, i: usize| {
        let mut p = params(net);
        if i.is_multiple_of(2) {
            p.fare_structure = None;
        }
        if i >= 2 {
            p.date = 20260718;
        }
        p
    };
    let expected = (0..4)
        .map(|i| {
            let mut p = policy(&reference, i);
            times.map(|t| {
                p.departure_time = t;
                crate::transit_travel_time_matrix(&reference, &points, &points, &p).unwrap()
            })
        })
        .collect::<Vec<_>>();
    let gate = std::sync::Mutex::new(());
    let read = |i: usize| {
        let p = policy(&shared, i % 4);
        drop(gate.lock().unwrap());
        let mut batch = TransitBatch::new(&shared, &points, &points, &p)
            .unwrap()
            .reuse_access();
        for (j, &t) in times.iter().enumerate() {
            if i >= 4 && j == 1 {
                p.cancel.cancel();
            }
            let actual = batch.matrix(t, 0..points.len());
            if i >= 4 && j > 0 {
                assert_eq!(actual, Err(RouteError::Cancelled));
            } else {
                assert_eq!(actual.as_ref().unwrap(), &expected[i % 4][j]);
            }
        }
    };
    // Start all eight independent callers before releasing the gate.
    // During unwinding the guard drops before the scope joins siblings.
    std::thread::scope(|scope| {
        let start = gate.lock().unwrap();
        for i in 0..8 {
            let read = &read;
            scope.spawn(move || read(i));
        }
        drop(start);
    });
    assert_eq!(shared.to_bytes(), saved);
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
    let mut table =
        Filtered::new(layer, &active, &allowed, &crate::CancelToken::default()).unwrap();
    table
        .restrict_window(layer, 28500, 5, 3600, &crate::CancelToken::default())
        .unwrap();
    assert!(table.draw_plan.starts.is_empty());
    assert!(table.draw_plan.headways.is_empty());
    assert!(table.groups.is_empty());
}

#[test]
fn passenger_options_do_not_build_matrix_timetables() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/fixture.zip"));
    let policy = params(&net);
    let mut p = crate::TripOptionsParams {
        date: policy.date,
        departure_time: policy.departure_time,
        time_window: 2,
        transit_modes: TransitMode::ALL.to_vec(),
        max_walk_time: 5,
        max_trip_duration: 60,
        n_threads: 1,
        ..crate::TripOptionsParams::default()
    };
    for (shortest, priced) in [(true, false), (true, true), (false, false), (false, true)] {
        p.max_options = usize::from(shortest);
        p.criteria = vec![crate::Criterion::Time];
        p.fare_structure = if priced {
            policy.fare_structure.clone()
        } else {
            None
        };
        FAST.set(0);
        PLANS.set(0);
        let rows = crate::trip_options(&net, &[(38.9, -77.05)], &[(38.91, -77.03)], &p).unwrap();
        assert!(!rows[0].is_empty());
        assert_eq!(
            (FAST.get(), PLANS.get()),
            (0, 0),
            "shortest={shortest}, priced={priced}"
        );
    }
}

#[test]
fn validate_selected_schedules_before_any_pair_reaches_a_stop() {
    check_invalid_schedule(
        include_bytes!("../../../../../tests/fixtures/fixture.zip"),
        false,
    );
    check_invalid_schedule(
        include_bytes!("../../../../../tests/fixtures/headways.zip"),
        true,
    );
}

fn check_invalid_schedule(feed: &[u8], frequency: bool) {
    let net = graph(feed);
    let (layer, data) = net.transit_parts().unwrap();
    let mut broken = layer.clone();
    let selected = broken
        .patterns
        .iter_mut()
        .flat_map(|p| p.trips.iter_mut())
        .find(|t| t.is_frequency() == frequency)
        .unwrap();
    selected.times = EventTimes::default();
    let policy = params(&net);
    let mut p = crate::TripOptionsParams {
        date: policy.date,
        departure_time: policy.departure_time,
        ..crate::TripOptionsParams::default()
    };
    let run = |p: &crate::TripOptionsParams| {
        crate::itinerary::trip_options_impl(
            net.street(),
            Some((&broken, data)),
            &[],
            &[],
            p,
            &net.option_cache,
        )
    };
    let mut errors = Vec::new();
    for (shortest, fares) in [(true, None), (false, None), (true, policy.fare_structure)] {
        p.max_options = usize::from(shortest);
        p.criteria = vec![crate::Criterion::Time];
        p.fare_structure = fares;
        p.transit_modes = TransitMode::ALL.to_vec();
        let RouteError::Invalid(message) = run(&p).unwrap_err() else {
            panic!("expected invalid timetable")
        };
        assert!(message.contains("has 0 times for"));
        errors.push(message);
        p.transit_modes = vec![TransitMode::Ferry];
        assert!(run(&p).is_ok());
    }
    assert!(errors.windows(2).all(|pair| pair[0] == pair[1]));
}

#[test]
fn validate_selected_frequency_templates_before_building_either_matrix_layout() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/headways.zip"));
    let (layer, data) = net.transit_parts().unwrap();
    let mut broken = layer.clone();
    let template = broken
        .patterns
        .iter_mut()
        .flat_map(|p| p.trips.iter_mut())
        .find(|t| t.is_frequency())
        .unwrap();
    template.times = EventTimes::default();
    let mut p = params(&net);
    for priced in [true, false] {
        if !priced {
            p.fare_structure = None;
        }
        let error = Query::new(net.street(), &broken, data, &[], &p).err();
        assert!(
            matches!(error, Some(RouteError::Invalid(message)) if message.contains("has 0 times for"))
        );
        let mut excluded = p.clone();
        excluded.transit_modes = vec![TransitMode::Ferry];
        assert!(Query::new(net.street(), &broken, data, &[], &excluded).is_ok());
    }
}
