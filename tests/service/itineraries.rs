//! Passenger options, transfer eligibility, service clocks and fare evidence.
use super::{build, loaded};
use std::sync::Arc;
use viafold::kernel::{self as k, Itinerary, Network, TransitMode, TripOptionsParams};

const A: (f64, f64) = (38.900, -77.050);
const X: (f64, f64) = (38.905, -77.040);
const B: (f64, f64) = (38.910, -77.030);
const CLOSED: &[u8] = include_bytes!("../fixtures/station_closed.zip");
const MINIMUM: &[u8] = include_bytes!("../fixtures/station_minimum.zip");

fn params() -> TripOptionsParams {
    let mut p = TripOptionsParams::default();
    p.transit_modes = TransitMode::ALL.to_vec();
    p.date = 20260715;
    p.departure_time = 28_500;
    p.time_window = 1;
    p.max_walk_time = 5;
    p.max_trip_duration = 60;
    p.max_rides = 2;
    p.n_threads = 2;
    p.criteria = vec![k::Criterion::Time];
    p
}

fn choose(p: &mut TripOptionsParams, shortest: bool, priced: bool) {
    p.max_options = usize::from(shortest);
    p.grouping = if shortest {
        k::OptionGrouping::Stops
    } else {
        k::OptionGrouping::Routes
    };
    p.criteria = vec![k::Criterion::Time];
    if !shortest && priced {
        p.criteria.push(k::Criterion::Fare);
    }
}

fn trips(it: &Itinerary) -> Vec<&str> {
    it.legs
        .iter()
        .filter(|l| l.pattern.is_some())
        .map(|l| l.trip_id.as_str())
        .collect()
}

fn fares(net: &Network) -> Arc<k::FareStructure> {
    Arc::new(k::setup_fare_structure(net, 2.50, "GENERIC").unwrap())
}

fn check_transfers(feed: &[u8], expected: Option<([&str; 2], i32)>) {
    let source = build(&[("connections.zip", feed)]).unwrap();
    for graph in [&source, &loaded(&source)] {
        let net = graph.network();
        for shortest in [true, false] {
            for priced in [false, true] {
                let mut p = params();
                choose(&mut p, shortest, priced);
                if priced {
                    p.fare_structure = Some(fares(net));
                    p.max_fare = 2.50;
                }
                let rows = k::trip_options(net, &[A, A, A], &[B, X, B], &p).unwrap();
                assert!(!net.transit().unwrap().has_frequencies());
                // Finishing the trip on the transfer platform stays legal.
                assert_eq!(rows[1].len(), 1);
                assert_eq!(rows[1][0].pair, 1);
                for i in [0, 2] {
                    let Some((ids, arrival)) = expected else {
                        assert!(
                            rows[i].is_empty(),
                            "prohibited change, shortest={shortest}, priced={priced}"
                        );
                        continue;
                    };
                    assert_eq!(rows[i].len(), 1);
                    let it = rows[i][0].itinerary.as_ref().unwrap();
                    assert_eq!(trips(it), ids);
                    assert_eq!(it.pair, i);
                    assert_eq!(it.option, 1);
                    assert_eq!(it.departure_s + it.total_duration_s, arrival);
                    assert_eq!(it.total_fare, priced.then_some(2.50));
                    assert_eq!(it.departure_s, p.departure_time);
                    assert!(it.legs.iter().all(|l| !l.expected_wait));
                    assert_eq!(
                        it.legs.iter().map(|l| l.wait_s + l.duration_s).sum::<i32>(),
                        it.total_duration_s
                    );
                }
            }
        }
    }
}

#[test]
fn prohibited_transfer_never_appears_in_a_passenger_itinerary() {
    check_transfers(CLOSED, None);
}

#[test]
fn minimum_transfer_means_waiting_for_the_next_suitable_trip() {
    check_transfers(MINIMUM, Some((["A:1", "B:2"], 31_201)));
}

#[test]
fn keep_a_later_feasible_inbound_and_the_most_specific_exception() {
    check_transfers(
        include_bytes!("../fixtures/later_inbound.zip"),
        Some((["A:2", "B:1"], 30_601)),
    );
    check_transfers(
        include_bytes!("../fixtures/specific_change.zip"),
        Some((["A:1", "B:1"], 30_601)),
    );
}

#[test]
fn passenger_changes_leave_the_sampled_matrix_contract_unchanged() {
    for feed in [CLOSED, MINIMUM] {
        let graph = build(&[("connections.zip", feed)]).unwrap();
        let net = graph.network();
        for priced in [false, true] {
            let mut p = k::TransitParams::default();
            p.date = 20260715;
            p.departure_time = 28500;
            p.time_window = 1;
            p.max_walk_time = 5;
            p.max_trip_duration = 60;
            p.max_rides = 2;
            p.draws_per_minute = 1;
            p.seed = Some(1729);
            if priced {
                p.fare_structure = Some(fares(net));
                p.max_fare = 2.50;
            }
            // Analysis still uses the physical change. The fare sampler
            // chooses a departure within the minute, not its first second.
            let sampled = k::transit_travel_time_matrix(net, &[A], &[B], &p).unwrap();
            assert_eq!(sampled.row(0), [Some(if priced { 34 } else { 35 })]);
        }
    }
}

#[test]
fn charge_both_boardings_and_replay_the_last_feasible_second() {
    let graph = build(&[("min.zip", MINIMUM)]).unwrap();
    let net = graph.network();
    let mut policy = fares(net);
    Arc::make_mut(&mut policy).max_discounted_transfers = 0.;
    let mut p = params();
    p.fare_structure = Some(policy);
    for shortest in [false, true] {
        choose(&mut p, shortest, true);
        for (start, possible) in [(28857, true), (28858, true), (28859, false)] {
            p.departure_time = start;
            for cap in [4.99, 5.0] {
                p.max_fare = cap;
                let rows = k::trip_options(net, &[A], &[B], &p).unwrap();
                if !possible || cap < 5. {
                    assert!(rows[0].is_empty(), "{start} {cap} {shortest}");
                    continue;
                }
                let it = rows[0][0].itinerary.as_ref().unwrap();
                assert_eq!(it.departure_s, start);
                assert_eq!(trips(it), ["A:2", "B:2"]);
                assert_eq!(it.total_fare, Some(5.));
                let costs: Vec<_> = it
                    .legs
                    .iter()
                    .filter(|l| l.pattern.is_some())
                    .map(|l| l.cumulative_fare)
                    .collect();
                assert_eq!(costs, [Some(2.5), Some(5.)]);
            }
        }
    }
}

#[test]
fn transfer_flags_route_filters_and_explicit_errors() {
    let source = build(&[("min.zip", MINIMUM)]).unwrap();
    let net = source.network();
    let layer = net.transit().unwrap();
    assert!(layer.has_transfer_constraints());
    assert!(!layer.has_frequencies());
    let mut p = params();
    p.grouping = k::OptionGrouping::Routes;
    p.time_window = 4;
    let rows = k::trip_options(net, &[A], &[B], &p).unwrap();
    assert_eq!(rows[0].len(), 1);
    assert_eq!(rows[0][0].departure_s, 28680);
    p.routes = Some(layer.exclude_routes(&[("min", "L:2")]).unwrap());
    assert!(k::trip_options(net, &[A], &[B], &p).unwrap()[0].is_empty());
    p.transit_modes.clear();
    assert!(matches!(
        k::trip_options(net, &[A], &[B], &p),
        Err(k::RouteError::Invalid(_))
    ));
    p.routes = None;
    p.cancel.cancel();
    assert!(matches!(
        k::trip_options(net, &[A], &[A], &p),
        Err(k::RouteError::Cancelled)
    ));
}

#[test]
fn preserve_placeholders_and_reject_unpaired_inputs_and_missing_fares() {
    let graph = build(&[("daily.zip", super::WEEK)]).unwrap();
    let net = graph.network();
    let mut p = params();
    let missing = (f64::NAN, A.1);
    for workers in [1, 4] {
        p.n_threads = workers;
        let result = k::trip_options(net, &[A, B, missing, X, A], &[B, A, B, B, B], &p).unwrap();
        assert_eq!(result.len(), 5);
        assert!(result[1].is_empty());
        assert!(result[2].is_empty());
        for i in [0, 3, 4] {
            let item = &result[i][0];
            assert_eq!(item.pair, i);
            assert_eq!(item.itinerary.as_ref().unwrap().pair, i);
            assert_eq!(item.arrival_s, 30601);
        }
    }
    assert!(k::trip_options(net, &[], &[], &p).unwrap().is_empty());
    assert!(matches!(
        k::trip_options(net, &[A], &[], &p),
        Err(k::RouteError::Invalid(_))
    ));
    p.max_fare = 2.5;
    assert!(matches!(
        k::trip_options(net, &[A], &[B], &p),
        Err(k::RouteError::Invalid(_))
    ));
}

#[test]
fn scheduled_and_sampled_fare_queries_use_distinct_departure_clocks() {
    let graph = build(&[("daily.zip", super::WEEK)]).unwrap();
    let net = graph.network();
    let mut p = params();
    p.max_options = 1;
    let layer = net.transit().unwrap();
    assert!(!layer.has_frequencies());
    assert!(!layer.has_transfer_constraints());
    for priced in [false, true] {
        if priced {
            p.fare_structure = Some(fares(net));
            p.sampling = k::DepartureSampling::Origin { seed: None };
            p.separate_street = true;
        }
        let rows = k::trip_options(net, &[A], &[B], &p).unwrap();
        let it = rows[0][0].itinerary.as_ref().unwrap();
        assert_eq!(it.departure_s, if priced { 28539 } else { 28500 });
        assert_eq!(it.departure_s + it.total_duration_s, 30601);
        assert_eq!(trips(it), ["A:1", "B:1"]);
        assert_eq!(it.total_fare, priced.then_some(2.5));
    }
}

#[test]
fn graph_frequency_evidence_is_independent_of_the_selected_wait() {
    for (bytes, estimated) in [
        (
            include_bytes!("../fixtures/headway_dwell.zip").as_slice(),
            true,
        ),
        (
            include_bytes!("../fixtures/exact_frequency.zip").as_slice(),
            false,
        ),
    ] {
        let graph = build(&[("frequency.zip", bytes)]).unwrap();
        let mut p = params();
        p.departure_time = 28800;
        p.timing.board_slack_s = 0;
        for g in [&graph, &loaded(&graph)] {
            let net = g.network();
            assert!(net.transit().unwrap().has_frequencies());
            let rows = k::trip_options(net, &[A], &[X], &p).unwrap();
            let it = rows[0][0].itinerary.as_ref().unwrap();
            let ride = it.legs.iter().find(|l| l.pattern.is_some()).unwrap();
            assert_eq!(ride.expected_wait, estimated);
            assert_eq!(ride.wait_s, if estimated { 150 } else { 299 });
            let mut strict = p.clone();
            strict.timing.allow_estimates = false;
            assert_eq!(
                k::trip_options(net, &[A], &[X], &strict).unwrap()[0].is_empty(),
                estimated
            );
        }
    }
}

#[test]
fn keep_the_direct_street_alternative_when_transit_is_faster() {
    let source = build(&[("connections.zip", MINIMUM)]).unwrap();
    let net = source.network();
    let mut p = params();
    p.max_walk_time = 40;
    p.time_window = 2;
    p.grouping = k::OptionGrouping::Routes;
    let options = k::trip_options(net, &[A], &[X], &p).unwrap();
    assert_eq!(options[0].len(), 2);
    let walk = options[0][0].itinerary.as_ref().unwrap();
    let bus = options[0][1].itinerary.as_ref().unwrap();
    assert!(trips(walk).is_empty());
    assert_eq!(trips(bus), ["A:1"]);
    assert!(walk.total_duration_s > bus.total_duration_s);
    assert_eq!((walk.option, bus.option), (1, 2));
    assert_eq!((walk.departure_s, bus.departure_s), (28500, 28560));
    p.transit_modes.clear();
    let independent = k::trip_options(net, &[A], &[X], &p).unwrap();
    assert_eq!(independent[0][0].itinerary.as_ref().unwrap(), walk);
}

#[test]
fn separate_street_keeps_a_transit_choice_and_the_original_clock() {
    let source = build(&[("daily.zip", super::WEEK)]).unwrap();
    let net = source.network();
    let mut p = k::TripOptionsParams::default();
    p.date = 20260715;
    p.departure_time = 28500;
    p.time_window = 1;
    p.transit_modes = TransitMode::ALL.to_vec();
    p.walk_speed = 8.0;
    p.sampling = k::DepartureSampling::Origin { seed: None };
    p.criteria = vec![k::Criterion::Time, k::Criterion::Fare];
    p.fare_structure = Some(fares(net));
    p.grouping = k::OptionGrouping::Routes;
    let run = |p: &k::TripOptionsParams| k::trip_options(net, &[A], &[X], p).unwrap().remove(0);
    let competed = run(&p);
    assert_eq!(competed.len(), 1);
    assert_eq!(competed[0].fare, Some(0.));
    p.separate_street = true;
    let separated = run(&p);
    assert_eq!(separated.len(), 2);
    assert_eq!(separated[0].departure_s, 28500);
    assert_eq!(separated[1].departure_s, 28539);
    assert_eq!(separated[1].fare, Some(2.5));
    assert_eq!(trips(separated[1].itinerary.as_ref().unwrap()), ["A:1"]);
    assert!(separated[1].total_time_s > separated[0].total_time_s);
    p.grouping = k::OptionGrouping::Stops;
    p.max_options = 1;
    assert_eq!(run(&p), competed);
}
#[test]
fn route_groups_preserve_feed_identity_ride_evidence_and_rank() {
    for feed in [super::WEEK, MINIMUM] {
        let engine = build(&[
            ("early.zip", feed),
            (
                "late.zip",
                include_bytes!("../fixtures/exact_frequency.zip"),
            ),
        ])
        .unwrap();
        let mut p = k::TripOptionsParams::default();
        p.transit_modes = TransitMode::ALL.to_vec();
        p.date = 20260715;
        p.departure_time = 28790;
        p.time_window = 4;
        p.max_walk_time = 5;
        p.grouping = k::OptionGrouping::Routes;
        p.criteria = vec![k::Criterion::Time];
        for graph in [&engine, &loaded(&engine)] {
            let net = graph.network();
            let layer = net.transit().unwrap();
            assert_eq!(layer.has_transfer_constraints(), feed == MINIMUM);
            let options = k::trip_options(net, &[A], &[X], &p).unwrap();
            assert_eq!(options[0].len(), 2);
            let mut ids = Vec::new();
            for (i, option) in options[0].iter().enumerate() {
                let it = option.itinerary.as_ref().unwrap();
                assert_eq!(it.option, i as u32 + 1);
                assert_eq!(it.option, option.option);
                let leg = it.legs.iter().find(|l| l.pattern.is_some()).unwrap();
                ids.push(leg.board_stop_id.as_str());
                assert_eq!(leg.route, "L:1");
                assert!(!leg.expected_wait);
                assert!(option.departures.windows(2).all(|pair| pair[0] < pair[1]));
                assert_eq!(option.departures.len(), option.totals_s.len());
                assert_eq!(option.totals_s.iter().min(), Some(&it.total_duration_s));
            }
            ids.sort_unstable();
            assert_eq!(ids, ["early:A", "late:A"]);
            let mut compact = p.clone();
            compact.itineraries = false;
            compact.max_options = 1;
            let mut first = options[0][0].clone();
            first.itinerary = None;
            assert_eq!(
                k::trip_options(net, &[A], &[X], &compact).unwrap(),
                [vec![first]]
            );
        }
    }
}
