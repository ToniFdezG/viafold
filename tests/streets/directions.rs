//! Direction is relative to the OSM node sequence, independently of incline.
use super::*;
use viafold::{AccessProfile, Coordinate, Engine, StopAccessRequest, StopDirection, TravelMode};

const MAP: &[u8] = include_bytes!("../fixtures/station_directions.osm.pbf");
const FEED: &[u8] = include_bytes!("../fixtures/walking_transfer.zip");
const CROSSINGS: [Point; 2] = [(38.905, -77.040), (38.906, -77.038)];

fn build(profile: AccessProfile, threads: usize, transit: bool) -> Network {
    let mut opt = k::BuildOptions::default();
    opt.profile = profile;
    opt.n_threads = threads;
    let feeds = [("walk.zip", FEED)];
    k::build_from_bytes(MAP, if transit { &feeds } else { &[] }, &opt).unwrap()
}

#[test]
fn directional_denials_intersect_without_granting_new_access() {
    for profile in [
        AccessProfile::Standard,
        AccessProfile::StepFree,
        AccessProfile::Wheelchair,
    ] {
        let net = build(profile, 1, false);
        assert_eq!(net.to_bytes(), build(profile, 4, false).to_bytes());
        let reload = Network::from_bytes(&net.to_bytes()).unwrap();
        let edges = k::street_edges(&net);
        assert_eq!(edges, k::street_edges(&reload));
        let stairs = profile == AccessProfile::Standard;
        for (id, forward, backward) in [
            (401, stairs, false),
            (402, false, stairs),
            (403, true, false),
            (404, false, true),
            (405, false, true),
            (406, true, false),
            (407, false, false),
            (408, false, false),
            (409, false, false),
            (410, false, false),
            (411, false, stairs),
            (412, true, false),
        ] {
            let mut observed = [false; 2];
            let mut count = 0;
            for i in (0..edges.len()).filter(|&i| edges.osm_id(i) == id) {
                let geom = edges.geometry(i);
                let reverse = geom[0][0] > geom[1][0];
                observed[usize::from(reverse)] = edges.walk(i);
                if matches!(id, 405 | 406 | 409) {
                    assert!(edges.car(i) && edges.bicycle(i));
                }
                count += 1;
            }
            if forward || backward || id == 409 {
                assert_eq!(count, 2);
            }
            assert_eq!(observed, [forward, backward], "way {id}, {profile:?}");
        }
    }
}

#[test]
fn reverse_walks_and_matrices_cannot_climb_against_the_escalator() {
    for profile in [AccessProfile::Standard, AccessProfile::StepFree] {
        let net = build(profile, 2, false);
        let mut params = RouteParams::default();
        params.walk_speed = 3.6;
        params.max_trip_duration = 60;
        params.n_threads = 2;
        let stairs = profile == AccessProfile::Standard;
        for strategy in [
            StreetEngine::Search,
            StreetEngine::Hierarchy,
            StreetEngine::Auto,
        ] {
            params.engine = strategy;
            let times = table(&net, Mode::Walk, &CROSSINGS, &params);
            assert_eq!(times.get(0, 1), Some(if stairs { 3 } else { 4 }));
            assert_eq!(times.get(1, 0), Some(4));
        }
        let engine = Engine::new(Network::from_bytes(&net.to_bytes()).unwrap()).unwrap();
        for (a, b, diagonal) in [(0, 1, stairs), (1, 0, false)] {
            let mut q = request();
            q.mode = TravelMode::Walk;
            q.origin = coordinate(a);
            q.destination = coordinate(b);
            for timed in [true, false] {
                q.policy.walk_intersections = timed;
                q.policy.stairs_time_factor = 3.;
                for reverse in [false, true] {
                    q.arrive_by = reverse;
                    let ride = engine.route(&q).unwrap().unwrap();
                    let elapsed = ride.arrival_s - ride.departure_s;
                    let allowed = if diagonal { 205..=207 } else { 283..=291 };
                    assert!(
                        allowed.contains(&elapsed),
                        "{elapsed} s, {profile:?} {a} -> {b} timed={timed} reverse={reverse}"
                    );
                }
            }
        }
    }
}

fn coordinate(index: usize) -> Coordinate {
    let (lat, lon) = CROSSINGS[index];
    Coordinate::new(lon, lat)
}

pub(super) fn request() -> viafold::RouteRequest {
    serde_json::from_str(
        r#"{
        "origin":[-77.05,38.9],"destination":[-77.03,38.91],
        "at_s":28500,"date":20260715,
        "policy":{"board_slack_s":0,"transfer_slack_s":60},
        "limits":{"walk_minutes":5,"walk_kmh":3.6,"trip_minutes":60,"rides":2}
    }"#,
    )
    .unwrap()
}

#[test]
fn the_same_direction_applies_to_stop_access_and_the_two_vehicle_transfer() {
    let report = viafold::validate_gtfs(FEED).unwrap();
    assert_eq!((report.high, report.medium), (0, 0));
    let graph = build(AccessProfile::Standard, 2, true);
    let bytes = graph.to_bytes();
    for graph in [graph, Network::from_bytes(&bytes).unwrap()] {
        let engine = Engine::new(graph).unwrap();
        for timed in [false, true] {
            for i in [0, 1] {
                let mut walk = StopAccessRequest::new(coordinate(i));
                walk.walk_minutes = 4;
                walk.walk_kmh = 3.6;
                walk.walk_intersections = timed;
                let other = if i == 0 { "H:2" } else { "H:1" };
                for direction in [StopDirection::ToStops, StopDirection::FromStops] {
                    walk.direction = direction;
                    let answer = engine.stop_access(&walk).unwrap();
                    assert_eq!(
                        answer.stops.iter().any(|s| s.id == other),
                        (i == 0) == (direction == StopDirection::ToStops)
                    );
                }
            }
            let mut q = request();
            q.policy.walk_intersections = timed;
            for expected in [true, false] {
                let change = if expected { 205..=207 } else { 283..=291 };
                check_change(&engine, q.clone(), change);
                for (reverse, at, within) in [
                    (false, 28798, true),
                    (false, 28799, true),
                    (false, 28800, false),
                    (true, 30600, false),
                    (true, 30601, true),
                    (true, 30602, true),
                ] {
                    q.at_s = at;
                    q.arrive_by = reverse;
                    let ride = engine.route(&q).unwrap();
                    assert_eq!(
                        ride.is_some(),
                        expected && within,
                        "forward={expected} timed={timed} reverse={reverse} at={at}"
                    );
                }
                std::mem::swap(&mut q.origin, &mut q.destination);
            }
        }
    }
}

pub(super) fn check_change(
    engine: &Engine,
    mut q: viafold::RouteRequest,
    range: std::ops::RangeInclusive<u16>,
) {
    // Both vehicles are reachable with no margin. Establish the walk
    // independently of the connection cutoff, then test the last second.
    q.policy.transfer_slack_s = 0;
    let trip = engine.route(&q).unwrap().unwrap();
    let viafold::Leg::Walk(change) = &trip.journey.legs[2] else {
        panic!("missing outdoor transfer")
    };
    let seconds = u16::try_from(change.duration_seconds.unwrap()).unwrap();
    assert!(range.contains(&seconds), "change took {seconds} s");
    let margin = 300 - seconds;
    for arrive_by in [false, true] {
        for value in [margin - 1, margin, margin + 1] {
            q.arrive_by = arrive_by;
            q.at_s = if arrive_by { 30602 } else { 28798 };
            q.policy.transfer_slack_s = value;
            let single = engine.route(&q).unwrap();
            assert_eq!(single.is_some(), value <= margin);
            let matrix = viafold::JourneyMatrixRequest {
                mode: q.mode,
                date: q.date,
                at_s: vec![q.at_s],
                arrive_by,
                origins: vec![q.origin],
                destinations: vec![q.destination],
                policy: q.policy.clone(),
                allow_estimates: false,
                limits: q.limits.clone(),
                cell_budget: 1,
            };
            let mut cells = Vec::new();
            engine
                .journey_matrix(&matrix, |row| {
                    cells.extend_from_slice(row.cells);
                    Ok(())
                })
                .unwrap();
            match single {
                None => assert_eq!(cells, [viafold::JourneyCell::Unreachable]),
                Some(ride) => assert!(matches!(cells.as_slice(),
                    [viafold::JourneyCell::Found {departure_s, arrival_s, boardings: 2, ..}]
                    if (*departure_s, *arrival_s) == (ride.departure_s, ride.arrival_s)
                )),
            }
        }
    }
}
