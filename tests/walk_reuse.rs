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

#[test]
fn shared_transfers_keep_their_own_direction_speed_and_indoor_steps() {
    // The feeds deliberately reuse platform IDs. One change takes
    // an escalator, the other crosses two fractional corridors.
    let networks = [
        include_bytes!("fixtures/station_change.zip").as_slice(),
        include_bytes!("fixtures/station_clock.zip"),
    ]
    .map(|feed| {
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("line.zip", feed)],
            &Default::default(),
        )
        .unwrap()
        .to_bytes()
    });

    let mut base = query(0);
    base.origin = viafold::Coordinate::new(-77.05, 38.9);
    base.destination = viafold::Coordinate::new(-77.03, 38.91);
    base.at_s = 31_207;
    base.limits.walk_minutes = 5;
    base.policy.subway_access_s = 0;
    base.policy.pathway_timing = viafold::PathwayTiming::Otp;
    base.policy.exact_entrances = true;
    base.policy.transfer_slack_mode = viafold::TransferSlackMode::AfterMinimum;

    let mut cases = Vec::new();
    for i in 0..14 {
        let mut q = base.clone();
        q.policy.transfer_slack_s = 60;
        match i {
            0 => (),
            1 => q.policy.transfer_slack_s = 61,
            2 => q.policy.transfer_slack_s = 59,
            3 => q.policy.walk_intersections = true,
            4 => q.policy.stairs_time_factor = 2.,
            5 => q.limits.walk_kmh = 3.5999999999,
            6 => q.limits.walk_kmh = 5.4,
            7 => q.policy.pathway_timing = viafold::PathwayTiming::PerStep,
            8 => q.policy.pathway_timing = viafold::PathwayTiming::WalkSpeed,
            9 => std::mem::swap(&mut q.origin, &mut q.destination),
            10 => {
                q.arrive_by = false;
                q.at_s = 28500;
            }
            11 => q.at_s = 30_606,
            12 => q.policy.exact_entrances = false,
            _ => q.allow_estimates = false,
        }
        let expected = networks
            .each_ref()
            .map(|bytes| result(&load(bytes), &q).unwrap());
        cases.push((q, expected));
    }
    assert_ne!(cases[0].1[0], cases[0].1[1]);
    assert_ne!(cases[0].1[0], cases[1].1[0]);
    assert_eq!(cases[9].1[0], b"[]");
    assert_eq!(cases[11].1[0], b"[]");
    let a = load(&networks[0]);
    let b = load(&networks[1]);
    let shared = [&a, &b];
    let work = &cases;
    std::thread::scope(|scope| {
        for offset in 0..4 {
            scope.spawn(move || {
                for i in 0..2 * work.len() {
                    let (q, expected) = &work[(i + offset) % work.len()];
                    for (g, net) in shared.into_iter().enumerate() {
                        assert_eq!(result(net, q).unwrap(), expected[g]);
                    }
                }
            });
        }
    });
    let token = CancelToken::new();
    token.cancel();
    assert!(
        a.plan_with_cancel(&cases[0].0, 4, &token)
            .unwrap_err()
            .contains("cancelled")
    );
    assert_eq!(result(&a, &cases[0].0).unwrap(), cases[0].1[0]);
    for (net, bytes) in shared.iter().zip(networks) {
        assert_eq!(net.network().to_bytes(), bytes);
        assert_eq!(result(&load(&bytes), &base), result(net, &base));
    }
}
