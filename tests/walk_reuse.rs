//! Independent, serialized plans are the oracle for a shared graph.
//! Exercise calls at different clocks and policies on the same pair.
use serde_json::json;
use viafold::kernel::{BuildOptions, Network, build_from_bytes};
use viafold::{CancelToken, Engine, RouteRequest, StopAccessRequest, StopDirection};

fn fixture() -> Vec<u8> {
    build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("evidence.zip", include_bytes!("fixtures/evidence.zip"))],
        &BuildOptions::default(),
    )
    .unwrap()
    .to_bytes()
}

fn load(bytes: &[u8]) -> Engine {
    Engine::new(Network::from_bytes(bytes).unwrap()).unwrap()
}

fn query(i: usize) -> RouteRequest {
    let mut q: RouteRequest = serde_json::from_value(json!({
        "date": 20260715, "at_s": 29402, "arrive_by": true,
        "origin": [-77.05, 38.901], "destination": [-77.04, 38.905],
        "allow_estimates": true, "policy": {"board_slack_s": 0, "subway_access_s": 120},
        "limits": {"walk_minutes": 3, "trip_minutes": 60, "rides": 2}
    }))
    .unwrap();
    q.policy.interpolation = viafold::Interpolation::EqualStops;
    match i {
        0 => (),
        1 => q.policy.subway_access_s = 0,
        2 => q.limits.walk_minutes = 2,
        3 => q.at_s -= 2,
        4 => q.policy.walk_intersections = true,
        5 => q.policy.stairs_time_factor = 2.5,
        6 => q.limits.walk_kmh = 6.1,
        7 => std::mem::swap(&mut q.origin, &mut q.destination),
        8 => q.allow_estimates = false,
        _ => {
            q.arrive_by = false;
            q.at_s = 8 * 3600 + 2 * 60 + 59;
        }
    }
    q
}

fn result(net: &Engine, q: &RouteRequest) -> Result<Vec<u8>, String> {
    net.plan(q, 4)
        .map(|options| serde_json::to_vec(&options).unwrap())
}

#[test]
fn concurrent_plans_keep_independent_clocks_drawings_and_station_rules() {
    let bytes = fixture();
    let cases: Vec<_> = (0..10)
        .map(|i| {
            let q = query(i);
            let expected = result(&load(&bytes), &q);
            (q, expected)
        })
        .collect();
    assert!(cases[0].1.as_ref().unwrap().len() > 2);
    assert_ne!(cases[0].1, cases[1].1);
    assert_eq!(cases[2].1.as_ref().unwrap(), b"[]");
    let shared = &load(&bytes);
    let work = &cases;
    std::thread::scope(|scope| {
        for offset in 0..4 {
            scope.spawn(move || {
                for j in 0..(2 * work.len()) {
                    let (q, expected) = &work[(offset + j) % work.len()];
                    assert_eq!(&result(shared, q), expected);
                }
            });
        }
    });
    assert_eq!(shared.network().to_bytes(), bytes);
}

#[test]
fn platform_inspection_and_plan_share_only_the_raw_walk() {
    let bytes = fixture();
    let net = load(&bytes);
    let q = query(0);
    for (point, direction) in [
        (q.origin, StopDirection::ToStops),
        (q.destination, StopDirection::FromStops),
    ] {
        let mut stop = StopAccessRequest::new(point);
        stop.walk_minutes = q.limits.walk_minutes;
        stop.walk_kmh = q.limits.walk_kmh;
        stop.direction = direction;
        stop.max_results = 1;
        assert_eq!(net.stop_access(&stop).unwrap().stops.len(), 1);
    }
    assert_eq!(result(&net, &q), result(&load(&bytes), &q));
    let token = CancelToken::new();
    token.cancel();
    assert!(
        net.plan_with_cancel(&q, 4, &token)
            .unwrap_err()
            .contains("cancelled")
    );
    assert_eq!(result(&net, &q), result(&load(&bytes), &q));
}

#[test]
fn off_path_walks_keep_the_last_second_and_the_original_drawing() {
    let bytes = fixture();
    let shared = load(&bytes);
    let mut q = query(0);
    q.limits.transit_modes = Some(vec!["FERRY".into()]);
    q.limits.walk_minutes = 5;
    q.origin = viafold::Coordinate::new(-77.04965, 38.9);
    for turns in [false, true] {
        q.policy.walk_intersections = turns;
        for reverse in [false, true] {
            q.arrive_by = reverse;
            let mut found = 0;
            for (lon, lat) in [
                (-77.04955, 38.9),
                (-77.05, 38.901),
                (-77.048, 38.901),
                (-77.05, 38.909),
            ] {
                q.destination = viafold::Coordinate::new(lon, lat);
                q.policy.direct_walk_s = None;
                let first = load(&bytes).route(&q).unwrap();
                let Some(trip) = first else {
                    assert!(shared.route(&q).unwrap().is_none());
                    continue;
                };
                found += 1;
                let secs = trip.arrival_s - trip.departure_s;
                assert!(secs > 0);
                for bound in [secs - 1, secs, secs + 1, 1800] {
                    q.policy.direct_walk_s = Some(bound);
                    let oracle = load(&bytes).route(&q).unwrap();
                    assert_eq!(oracle.is_some(), bound >= secs);
                    assert_eq!(
                        serde_json::to_value(shared.route(&q).unwrap()).unwrap(),
                        serde_json::to_value(&oracle).unwrap()
                    );
                }
            }
            assert!((2..4).contains(&found));
        }
    }
}
