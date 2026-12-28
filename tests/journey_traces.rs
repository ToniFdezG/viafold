//! Sparse assignment uses the very same labels as the dense clock search.
use viafold::kernel::{self as k, JourneyOutcome as Outcome, JourneyWindow as Window};

const A: (f64, f64) = (38.9, -77.05);
const X: (f64, f64) = (38.905, -77.04);
const B: (f64, f64) = (38.91, -77.03);
const TRIP: Window = Window {
    start_s: 28500,
    deadline_s: 32100,
    arrive_by: false,
};

fn graph(feed: &[u8]) -> k::Network {
    let g = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("line.zip", feed)],
        &Default::default(),
    )
    .unwrap();
    k::Network::from_bytes(&g.to_bytes()).unwrap()
}
fn params() -> k::TripOptionsParams {
    let mut p = k::TripOptionsParams::default();
    p.date = 20260715;
    p.max_walk_time = 3;
    p.max_rides = 2;
    p.transit_modes = vec![k::TransitMode::Bus];
    p.n_threads = 1;
    p.timing.allow_estimates = false;
    p
}

#[test]
fn sparse_pairs_match_the_clock_diagonal_across_workers_and_service_types() {
    let windows = [
        TRIP,
        Window {
            arrive_by: true,
            deadline_s: 30601,
            start_s: 27001,
        },
        Window {
            arrive_by: true,
            deadline_s: 30600,
            start_s: 27000,
        },
        Window {
            start_s: 29000,
            ..TRIP
        },
        TRIP,
        TRIP,
    ];
    let origins = [A, A, A, A, X, A];
    let destinations = [B, B, B, B, X, X];
    for file in [
        &include_bytes!("fixtures/fixture.zip")[..],
        include_bytes!("fixtures/through.zip"),
        include_bytes!("fixtures/loop.zip"),
        include_bytes!("fixtures/headway_dwell.zip"),
        include_bytes!("fixtures/exact_frequency.zip"),
    ] {
        let net = graph(file);
        for estimates in [false, true] {
            let mut p = params();
            p.transit_modes.push(k::TransitMode::Rail);
            p.timing.allow_estimates = estimates;
            let grid = k::journey_times(&net, &origins, &destinations, &windows, &p).unwrap();
            let batch = || k::journey_traces(&net, &origins, &destinations, &windows, &p).unwrap();
            let traces = batch();
            assert_eq!(traces.len(), windows.len());
            p.n_threads = 3;
            assert_eq!(
                traces,
                k::journey_traces(&net, &origins, &destinations, &windows, &p).unwrap()
            );
            for (i, t) in traces.iter().enumerate() {
                assert_eq!(t.outcome, grid[i][i]);
                let Outcome::Found(time) = t.outcome else {
                    assert!(t.rides.is_empty());
                    continue;
                };
                assert_eq!(
                    time.boardings as usize,
                    t.rides.iter().filter(|r| !r.stay_seated).count()
                );
                let mut last = time.departure_s;
                for r in &t.rides {
                    assert!(
                        last <= r.board_s
                            && r.board_s <= r.alight_s
                            && r.alight_s <= time.arrival_s
                    );
                    assert!(r.board_pos < r.alight_pos);
                    last = r.alight_s;
                }
            }
        }
    }
}

#[test]
fn failed_later_probe_cannot_replace_the_selected_linked_trips() {
    let net = graph(include_bytes!("fixtures/through.zip"));
    let layer = net.transit().unwrap();
    let deadline = Window {
        arrive_by: true,
        deadline_s: 30601,
        start_s: 27001,
    };
    let mut p = params();
    p.max_rides = 1;
    let bus_only = k::journey_traces(&net, &[A], &[B], &[deadline], &p).unwrap();
    assert_eq!(bus_only[0].outcome, Outcome::Unreachable);
    p.transit_modes.push(k::TransitMode::Rail);
    let traces = k::journey_traces(&net, &[A, A], &[B, B], &[TRIP, deadline], &p).unwrap();
    assert_eq!(traces[0].rides, traces[1].rides);
    assert!(
        matches!(traces[1].outcome,Outcome::Found(t) if t.departure_s==28858 && t.arrival_s==30601 && t.boardings==1)
    );
    let legs: Vec<_> = traces[1]
        .rides
        .iter()
        .map(|r| {
            let v = layer.vehicle_at(r.pattern, r.trip).unwrap();
            (v.id(), r.stay_seated, r.board_s, r.alight_s)
        })
        .collect();
    assert_eq!(
        legs,
        [("A:2", false, 28920, 29520), ("B:1", true, 29700, 30600)]
    );
    assert!(layer.vehicle_at(u32::MAX, 0).is_none());
    assert!(layer.vehicle_at(0, u32::MAX).is_none());
}

#[test]
fn second_visit_to_the_same_stop_keeps_its_sparse_source_sequence() {
    let net = graph(include_bytes!("fixtures/loop.zip"));
    let rows = k::journey_traces(
        &net,
        &[A],
        &[B],
        &[Window {
            start_s: 29000,
            ..TRIP
        }],
        &params(),
    )
    .unwrap();
    let r = rows[0].rides[0];
    assert_eq!(
        (r.board_pos, r.alight_pos, r.board_s, r.alight_s),
        (2, 3, 29310, 30000)
    );
    let v = net
        .transit()
        .unwrap()
        .vehicle_at(r.pattern, r.trip)
        .unwrap();
    assert_eq!(v.call(0, false).unwrap().stop_sequence, 0);
    assert_eq!(v.call(r.board_pos, false).unwrap().stop_sequence, 42);
    assert_eq!(v.call(r.alight_pos, false).unwrap().stop_sequence, 100);
    assert!(v.call(4, true).is_none());
}

#[test]
fn headways_do_not_leak_into_strict_results_or_identify_a_vehicle() {
    let net = graph(include_bytes!("fixtures/headway_dwell.zip"));
    let mut p = params();
    let strict = k::journey_traces(&net, &[A], &[X], &[TRIP], &p).unwrap();
    assert_eq!(strict[0].outcome, Outcome::EstimatesRequired);
    assert!(strict[0].rides.is_empty());
    p.timing.allow_estimates = true;
    let relaxed = k::journey_traces(&net, &[A], &[X], &[TRIP], &p).unwrap();
    assert!(matches!(relaxed[0].outcome,Outcome::Found(t) if t.estimated));
    assert!(relaxed[0].rides[0].expected);
}

#[test]
fn direct_trips_errors_and_cancellation_have_distinct_results() {
    let net = graph(include_bytes!("fixtures/fixture.zip"));
    let mut p = params();
    p.transit_modes.clear();
    let direct = k::journey_traces(&net, &[A], &[A], &[TRIP], &p).unwrap();
    assert!(matches!(direct[0].outcome,Outcome::Found(t) if t.boardings==0));
    assert!(direct[0].rides.is_empty());
    assert!(k::journey_traces(&net, &[A], &[B], &[], &p).is_err());
    assert!(k::journey_traces(&net, &[A], &[], &[TRIP], &p).is_err());
    p.cancel.cancel();
    assert!(k::journey_traces(&net, &[A], &[B], &[TRIP], &p).is_err());
}
