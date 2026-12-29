//! Route alternatives must survive a common onward trip and a tight margin.
use super::{build, loaded};
use viafold::kernel::{self as k, DepartureSampling, OptionGrouping, TripOptionsParams};

const A: (f64, f64) = (38.900, -77.050);
const X: (f64, f64) = (38.905, -77.040);
const B: (f64, f64) = (38.910, -77.030);
const TIES: &[u8] = include_bytes!("../fixtures/route_ties.zip");

fn params() -> TripOptionsParams {
    let mut p = TripOptionsParams::default();
    p.date = 20260715;
    p.departure_time = 28500;
    p.time_window = 1;
    p.max_walk_time = 5;
    p.max_trip_duration = 60;
    p.max_rides = 2;
    p.transit_modes = k::TransitMode::ALL.to_vec();
    p.criteria = vec![k::Criterion::Time];
    p.sampling = DepartureSampling::Origin { seed: None };
    p.separate_street = true;
    p.grouping = OptionGrouping::Routes;
    p
}

fn rows(choices: &[k::Itinerary]) -> Vec<(String, i32, i32)> {
    let mut times: Vec<_> = choices
        .iter()
        .map(|it| {
            let first = it.legs.iter().find(|l| l.pattern.is_some()).unwrap();
            (
                first.route.clone(),
                it.departure_s,
                it.departure_s + it.total_duration_s,
            )
        })
        .collect();
    times.sort_unstable();
    times
}

#[test]
fn recover_tied_routes_at_the_interchange_and_after_the_shared_ride() {
    let graph = build(&[("ties.zip", TIES)]).unwrap();
    for graph in [&graph, &loaded(&graph)] {
        let net = graph.network();
        for minutes in [0, 1] {
            let mut p = params();
            p.grouping = OptionGrouping::RoutesWithin {
                seconds: minutes * 60,
                max_labels: 1000,
            };
            let mut previous = k::ItineraryParams::default();
            previous.transit_modes = p.transit_modes.clone();
            previous.date = p.date;
            previous.departure_time = p.departure_time;
            previous.time_window = p.time_window;
            previous.max_walk_time = p.max_walk_time;
            previous.max_trip_duration = p.max_trip_duration;
            previous.max_rides = p.max_rides;
            previous.shortest_path = false;
            previous.suboptimal_minutes = minutes as i32;
            let old = k::detailed_itineraries(net, &[A, A], &[X, B], &previous).unwrap();
            let new = k::trip_options(net, &[A, A], &[X, B], &p).unwrap();
            for (i, choices) in new.into_iter().enumerate() {
                let list: Vec<_> = choices.into_iter().map(|o| o.itinerary.unwrap()).collect();
                assert_eq!(rows(&list), rows(&old[i]), "pair {i}, margin {minutes}");
            }
        }
    }
}
#[test]
fn the_margin_is_inclusive_before_and_after_a_shared_ride() {
    let source = build(&[("ties.zip", TIES)]).unwrap();
    let mut p = params();
    for graph in [&source, &loaded(&source)] {
        for (seconds, count) in [(0, 2), (59, 2), (60, 3), (61, 4)] {
            p.grouping = OptionGrouping::RoutesWithin {
                seconds,
                max_labels: 1000,
            };
            // Enumerate the four published feeder arrivals. Even a slower
            // feeder reaches the same train, when it survives at the stop.
            let arrivals = [
                ("L:1", 29401),
                ("tie", 29401),
                ("plus|60", 29461),
                ("plus|61", 29462),
            ];
            let rows_by_pair = k::trip_options(graph.network(), &[A, A], &[X, B], &p).unwrap();
            for (i, choices) in rows_by_pair.into_iter().enumerate() {
                let paths: Vec<_> = choices.into_iter().map(|o| o.itinerary.unwrap()).collect();
                let mut expected = arrivals[..count]
                    .iter()
                    .map(|&(id, t)| (id.to_string(), 28539, if i == 0 { t } else { 30601 }))
                    .collect::<Vec<_>>();
                expected.sort_unstable();
                assert_eq!(rows(&paths), expected);
                for it in paths {
                    let elapsed: i32 = it.legs.iter().map(|leg| leg.wait_s + leg.duration_s).sum();
                    assert_eq!(elapsed, it.total_duration_s);
                    assert_eq!(it.pair, i);
                }
            }
        }
    }
}

#[test]
fn reaching_a_label_limit_rejects_the_whole_search_without_poisoning_the_index() {
    let graph = build(&[("ties.zip", TIES)]).unwrap();
    let net = graph.network();
    let mut p = params();
    p.max_options = 1;
    p.n_threads = 2;
    let run = |p: &TripOptionsParams| k::trip_options(net, &[A, A], &[A, B], p);
    let ordinary = run(&p).unwrap();
    for max_labels in [0, 1] {
        p.grouping = OptionGrouping::RoutesWithin {
            seconds: 60,
            max_labels,
        };
        assert!(matches!(run(&p), Err(k::RouteError::Invalid(s)) if s.contains("max_labels")));
    }
    p.grouping = OptionGrouping::RoutesWithin {
        seconds: 60,
        max_labels: 1000,
    };
    assert_eq!(run(&p).unwrap()[1].len(), 1);
    p.grouping = OptionGrouping::Routes;
    assert_eq!(run(&p).unwrap(), ordinary);
}

#[test]
fn a_time_margin_requires_plain_scheduled_service_and_no_fare_model() {
    let mut p = params();
    p.grouping = OptionGrouping::RoutesWithin {
        seconds: 60,
        max_labels: 1000,
    };
    let invalid = |feed: &[u8], p: &TripOptionsParams| {
        let graph = build(&[("service.zip", feed)]).unwrap();
        assert!(
            matches!(k::trip_options(graph.network(), &[A], &[X], p), Err(k::RouteError::Invalid(s)) if s.contains("RoutesWithin"))
        );
    };
    invalid(include_bytes!("../fixtures/station_closed.zip"), &p);
    invalid(include_bytes!("../fixtures/station_minimum.zip"), &p);
    invalid(include_bytes!("../fixtures/headway_dwell.zip"), &p);
    p.criteria.push(k::Criterion::Walk);
    invalid(TIES, &p);
    p.criteria.pop();
    let source = build(&[("service.zip", TIES)]).unwrap();
    p.fare_structure = Some(
        k::setup_fare_structure(source.network(), 2.50, "GENERIC")
            .unwrap()
            .into(),
    );
    invalid(TIES, &p);
}
#[test]
fn the_door_margin_keeps_a_change_after_a_different_final_stop() {
    let graph = build(&[("two.zip", include_bytes!("../fixtures/route_egress.zip"))]).unwrap();
    let mut p = params();
    let mut previous = k::ItineraryParams::default();
    previous.date = p.date;
    previous.departure_time = p.departure_time;
    previous.time_window = 1;
    previous.max_walk_time = p.max_walk_time;
    previous.transit_modes = p.transit_modes.clone();
    previous.shortest_path = false;
    previous.suboptimal_minutes = 1;
    let old = k::detailed_itineraries(graph.network(), &[A], &[B], &previous).unwrap();
    assert_eq!(
        rows(&old[0]),
        [("L:1".into(), 28539, 30601), ("L:3".into(), 28539, 30571)]
    );
    for (seconds, count) in [(0, 1), (29, 1), (30, 2), (31, 2), (60, 2)] {
        p.grouping = OptionGrouping::RoutesWithin {
            seconds,
            max_labels: 1000,
        };
        let choices = &k::trip_options(graph.network(), &[A], &[B], &p).unwrap()[0];
        let clocks = choices
            .iter()
            .map(|o| (o.transfers, o.arrival_s))
            .collect::<Vec<_>>();
        assert_eq!(
            clocks,
            [(0, 30571), (1, 30601)][..count],
            "margin {seconds}"
        );
    }
}
#[test]
fn walking_ties_do_not_expand_the_time_margin() {
    let source = build(&[("walk.zip", include_bytes!("../fixtures/route_walk.zip"))]).unwrap();
    let mut p = params();
    for seconds in [0, 59, 60, 61] {
        p.grouping = OptionGrouping::RoutesWithin {
            seconds,
            max_labels: 1000,
        };
        let run = |less_walk| {
            let mut query = p.clone();
            query.timing.prefer_less_walking = less_walk;
            let opts = k::trip_options(source.network(), &[A], &[B], &query).unwrap();
            let paths = opts
                .into_iter()
                .flatten()
                .map(|o| o.itinerary.unwrap())
                .collect::<Vec<_>>();
            rows(&paths)
        };
        let timed = run(false);
        assert_eq!(
            timed.len(),
            2 + usize::from(seconds >= 60) + usize::from(seconds >= 61)
        );
        assert_eq!(timed, run(true), "margin {seconds}");
    }
}
