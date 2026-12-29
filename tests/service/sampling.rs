//! Ordered departure clocks and deterministic passenger results across workers.
use super::{WEEK, build, loaded};
use std::sync::Barrier;
use viafold::kernel::{self as k, DepartureSampling, RouteError, TripOptionsParams};

const A: (f64, f64) = (38.900, -77.050);
const X: (f64, f64) = (38.905, -77.040);
const B: (f64, f64) = (38.910, -77.030);

fn params(seed: Option<i32>) -> TripOptionsParams {
    let mut p = TripOptionsParams::default();
    p.date = 20260715;
    p.departure_time = 28500;
    p.time_window = 4;
    p.sampling = DepartureSampling::Origin { seed };
    p
}

#[test]
fn the_origin_and_seed_choose_clocks_independently_of_batch_order() {
    // Recorded before sharing the matrix sampler with passenger options.
    let engine = build(&[("daily.zip", WEEK)]).unwrap();
    for graph in [&engine, &loaded(&engine)] {
        let net = graph.network();
        for (seed, a, x) in [
            (
                None,
                [28539, 28578, 28658, 28704],
                [28527, 28598, 28675, 28734],
            ),
            (
                Some(1729),
                [28544, 28620, 28662, 28724],
                [28516, 28558, 28622, 28704],
            ),
            (
                Some(-25),
                [28507, 28574, 28634, 28701],
                [28534, 28584, 28620, 28707],
            ),
        ] {
            for workers in [1, 4] {
                let mut p = params(seed);
                p.n_threads = workers;
                for origins in [[A, X, A, X], [X, A, X, A]] {
                    let rows = k::trip_options(net, &origins, &[B; 4], &p).unwrap();
                    for (i, row) in rows.iter().enumerate() {
                        assert_eq!(row.len(), 1);
                        let it = &row[0];
                        assert_eq!(it.pair, i);
                        assert_eq!(it.departures, if origins[i] == A { a } else { x });
                        assert_eq!(it.totals_s, [it.total_time_s; 4]);
                        assert_eq!(it.departure_s, it.departures[0]);
                        assert_eq!(it.itinerary.as_ref().unwrap().departure_s, it.departure_s);
                    }
                }
            }
        }
    }
}

#[test]
fn simultaneous_fare_queries_use_private_draws_and_cancellation() {
    let graph = build(&[("daily.zip", WEEK)]).unwrap();
    let mut query = params(None);
    query.max_walk_time = 5;
    query.transit_modes = k::TransitMode::ALL.to_vec();
    query.fare_structure = Some(
        k::setup_fare_structure(graph.network(), 2.5, "GENERIC")
            .unwrap()
            .into(),
    );
    query.criteria = vec![k::Criterion::Time];
    query.n_threads = 1;
    let mut other = query.clone();
    other.sampling = DepartureSampling::Origin { seed: Some(1729) };
    let queries = [query, other];
    let search =
        |net: &k::Network, p: &TripOptionsParams| k::trip_options(net, &[A, A], &[B, X], p);
    let controls = queries
        .each_ref()
        .map(|p| search(graph.network(), p).unwrap());
    assert_ne!(controls[0][0][0].departures, controls[1][0][0].departures);
    let cold = loaded(&graph);
    let barrier = Barrier::new(8);
    std::thread::scope(|scope| {
        for id in 0..8 {
            let (queries, controls, barrier, net) = (&queries, &controls, &barrier, cold.network());
            scope.spawn(move || {
                barrier.wait();
                for turn in 0..8 {
                    let i = (id + turn) % 2;
                    let mut p = queries[i].clone();
                    p.cancel = k::CancelToken::new();
                    if id == turn {
                        p.cancel.cancel();
                        assert_eq!(search(net, &p), Err(RouteError::Cancelled));
                    } else {
                        assert_eq!(search(net, &p).unwrap(), controls[i]);
                    }
                }
            });
        }
    });
}

#[test]
fn reject_unsupported_draws_before_routing_and_do_not_move_fixed_clocks() {
    let engine = build(&[("daily.zip", WEEK)]).unwrap();
    let net = engine.network();
    let mut p = params(None);
    p.time_window = 200;
    assert!(
        matches!(k::trip_options(net, &[], &[], &p), Err(RouteError::Invalid(s)) if s.contains("200"))
    );
    p.time_window = 1;
    p.arrive_by_s = Some(30601);
    assert!(
        matches!(k::trip_options(net, &[A], &[B], &p), Err(RouteError::Invalid(s)) if s.contains("sampling"))
    );
    p.arrive_by_s = None;
    let window = k::JourneyWindow {
        start_s: 28500,
        deadline_s: 30601,
        arrive_by: false,
    };
    assert!(
        matches!(k::journey_times(net, &[A], &[B], &[window], &p), Err(RouteError::Invalid(s)) if s.contains("sampling"))
    );
    let demand = k::FrequencyDemand {
        origin: A,
        destination: B,
        start_s: 28500,
        passengers: 1.,
    };
    assert!(
        matches!(k::frequency_assignment(net, &[demand], 60, &p), Err(RouteError::Invalid(s)) if s.contains("sampling"))
    );
}
