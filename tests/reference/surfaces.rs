//! Compare single-origin reference calls to simultaneous batches on a
//! reopened graph. The linked cells are reusable across policies. The
//! sampled stop arrivals and walking budget belong to the caller.
use super::{GRID, HEADWAYS, TIMETABLE, compact, points};
use compact::{CancelToken, Network, RouteError, TransitParams, transit_travel_time_surface};
use std::sync::Barrier;

#[test]
fn concurrent_surface_queries_keep_their_own_walks_clocks_and_cancellation() {
    let source = compact::build_from_bytes(
        GRID,
        &[
            ("headways.zip", HEADWAYS),
            ("scheduled.zip", TIMETABLE),
            (
                "station.zip",
                include_bytes!("../fixtures/pathways.zip").as_slice(),
            ),
        ],
        &Default::default(),
    )
    .unwrap();
    let saved = source.to_bytes();
    let shared = Network::from_bytes(&saved).unwrap();
    let places = &points()[..5];
    let mut cases = Vec::new();
    for (i, (speed, walk, trip)) in [
        (1.3, 1, 60),
        (3.6, 6, 6),
        (4.52, 20, 60),
        (6.0, 12, 10),
        (2.1, 10, 60),
        (1.8, 20, 120),
        (5.0, 6, 6),
        (4.52, 19, 60),
    ]
    .into_iter()
    .enumerate()
    {
        let mut p = TransitParams::default();
        p.date = 20260715;
        p.departure_time = 28_499 + i as i32;
        p.time_window = 3;
        p.draws_per_minute = 4;
        p.seed = Some(41);
        p.n_threads = 1;
        p.walk_speed = speed;
        p.max_walk_time = walk;
        p.max_trip_duration = trip;
        p.percentiles = vec![90, 10, 25, 50, 50];
        let reference = places
            .iter()
            .map(|&origin| transit_travel_time_surface(&source, &[origin], &p, 10).unwrap())
            .collect::<Vec<_>>();
        assert!(
            reference
                .iter()
                .any(|r| r.minutes(0, 0).iter().any(|&v| v < i32::MAX))
        );
        assert!(reference[3].minutes(0, 0).iter().all(|&v| v == i32::MAX));
        p.n_threads = 1 + i % 4;
        cases.push((p, reference));
    }

    let start = Barrier::new(cases.len());
    std::thread::scope(|scope| {
        for (i, (p, reference)) in cases.iter().enumerate() {
            let (start, net) = (&start, &shared);
            scope.spawn(move || {
                start.wait();
                for turn in 0..4 {
                    if turn == i % 4 {
                        let mut cancelled = p.clone();
                        cancelled.cancel = CancelToken::new();
                        cancelled.cancel.cancel();
                        assert_eq!(
                            transit_travel_time_surface(net, places, &cancelled, 10),
                            Err(RouteError::Cancelled)
                        );
                        continue;
                    }
                    let surface = transit_travel_time_surface(net, places, p, 10).unwrap();
                    for (origin, single) in reference.iter().enumerate() {
                        assert_eq!(surface.percentiles(), single.percentiles());
                        for k in 0..surface.percentiles().len() {
                            assert_eq!(surface.minutes(origin, k), single.minutes(0, k));
                        }
                    }
                }
            });
        }
    });
    assert_eq!(shared.to_bytes(), saved);
}
