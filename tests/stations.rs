//! Directed station graphs on a synthetic, fully known timetable.
use viafold::Engine;
use viafold::kernel::{BuildOptions, Network, build_from_bytes};

const STREETS: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const FEED: &[u8] = include_bytes!("fixtures/pathways.zip");

fn build(gtfs: &[u8]) -> Result<Engine, String> {
    let graph = build_from_bytes(STREETS, &[("city.zip", gtfs)], &BuildOptions::default())
        .map_err(|e| e.to_string())?;
    Engine::new(Network::from_bytes(&graph.to_bytes()).unwrap())
}

#[test]
fn invalid_station_rows_cannot_silently_create_street_shortcuts() {
    assert!(build(FEED).is_ok());
    for feed in [
        include_bytes!("fixtures/pathway_unknown.zip").as_slice(),
        include_bytes!("fixtures/pathway_duplicate.zip"),
        include_bytes!("fixtures/pathway_gate.zip"),
        include_bytes!("fixtures/pathway_negative.zip"),
        include_bytes!("fixtures/pathway_direct.zip"),
    ] {
        assert!(build(feed).is_err());
        let report = viafold::validate_gtfs(feed).unwrap();
        assert!(report.high > 0, "preflight passed a broken station graph");
    }
}
use viafold::kernel::StationOptions;

#[test]
fn reverse_signs_parallel_connectors_and_duration_evidence_survive_reload() {
    let graph = build(FEED).unwrap();
    let layer = graph.network().transit().unwrap();
    assert_eq!(layer.n_pathways(), 7);
    let path = |a: &str, b: &str, opts| layer.station_path("city", a, b, opts).unwrap();
    let basic = StationOptions::default();
    let stairs = path("N", "A", basic).unwrap();
    assert_eq!((stairs.seconds, stairs.distance_mm), (15, 11000));
    assert_eq!(stairs.steps[1].stairs, Some(-10));
    assert_eq!(stairs.steps[1].sign, "Platform A");
    let lift = StationOptions {
        step_free: true,
        ..basic
    };
    let route = path("N", "A", lift).unwrap();
    assert_eq!((route.seconds, route.distance_mm), (50, 4000));
    assert_eq!(route.steps[1].pathway, Some("lift"));
    assert_eq!(path("A", "G", lift).unwrap().steps[0].sign, "Elevator up");
    assert_eq!(path("A", "G", basic).unwrap().steps[0].stairs, Some(10));
    assert!(path("A", "N", basic).is_none());
    assert!(path("O", "B", basic).is_none());
    assert_eq!(path("B", "O", basic).unwrap().seconds, 7);
    assert_eq!(path("H:2", "H:1", lift).unwrap().steps[0].slope, -0.03);
    let slow = StationOptions {
        walk_kmh: 1.8,
        ..lift
    };
    assert_eq!(path("N", "A", slow).unwrap().seconds, 50);
    let long = path("E", "H:2", slow).unwrap();
    assert_eq!(long.seconds, 50 + 245);
    assert!(!long.steps[0].timed);
    assert!(long.steps[1].timed);
    assert!(path("E", "H:3", basic).is_none());
    assert!(
        path(
            "H:1",
            "H:2",
            StationOptions {
                max_slope: Some(0.02),
                ..lift
            }
        )
        .is_none()
    );
    assert!(
        path(
            "G",
            "A",
            StationOptions {
                min_width_m: Some(1.31),
                ..lift
            }
        )
        .is_none()
    );
    assert_eq!(
        path(
            "N",
            "A",
            StationOptions {
                max_distance_mm: Some(4000),
                ..basic
            }
        )
        .unwrap()
        .seconds,
        50
    );
    assert!(
        path(
            "N",
            "A",
            StationOptions {
                max_distance_mm: Some(3999),
                ..basic
            }
        )
        .is_none()
    );
    assert!(layer.station_path("wrong", "N", "A", basic).is_err());
    assert!(
        layer
            .station_path(
                "city",
                "N",
                "A",
                StationOptions {
                    walk_kmh: f64::NAN,
                    ..basic
                }
            )
            .is_err()
    );
    let blocked = build(include_bytes!("fixtures/pathway_blocked.zip")).unwrap();
    let layer = blocked.network().transit().unwrap();
    assert!(
        layer
            .station_path("city", "N", "A", basic)
            .unwrap()
            .is_some()
    );
    assert!(
        layer
            .station_path("city", "N", "A", lift)
            .unwrap()
            .is_none()
    );
}

fn full_ride() -> viafold::RouteRequest {
    serde_json::from_str(
        r#"{
        "origin":[-77.05,38.9],"destination":[-77.03,38.91],
        "at_s":28500,"date":20260715,
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}
    }"#,
    )
    .unwrap()
}

fn matrix(net: &Engine, kmh: f64) -> Vec<Option<u32>> {
    let q: viafold::MatrixRequest = serde_json::from_value(serde_json::json!({
        "date":20260715,"departures_s":[28500,28722,28723,28724,28725],
        "origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"walk_kmh":kmh}
    }))
    .unwrap();
    let mut values = Vec::new();
    net.matrix(&q, |r| {
        values.extend_from_slice(r.minutes);
        Ok(())
    })
    .unwrap();
    values
}

#[test]
fn station_edges_are_used_for_access_changes_and_egress_in_both_directions() {
    let graph = build(FEED).unwrap();
    for speed in [3.6, 1.8, 7.2, 3.6] {
        let mut q = full_ride();
        q.limits.walk_kmh = speed;
        let result = graph.route(&q).unwrap().unwrap();
        assert_eq!(result.arrival_s, 30608);
        let walks: Vec<_> = result
            .journey
            .legs
            .iter()
            .filter_map(|l| match l {
                viafold::Leg::Walk(w) => w.duration_seconds,
                _ => None,
            })
            .collect();
        assert_eq!(walks, [16, 30, 8]);
        assert_steps(
            &result,
            &[("north", 5), ("stairs", 10), ("short", 30), ("exit", 7)],
        );
        q.arrive_by = true;
        q.at_s = result.arrival_s;
        let latest = graph.route(&q).unwrap().unwrap();
        assert_eq!(latest.departure_s, 28800 - 61 - 16);
        q.at_s -= 1;
        assert!(graph.route(&q).unwrap().is_none());
        assert_eq!(
            matrix(&graph, speed),
            [Some(35), Some(31), Some(31), None, None]
        );
    }
}

fn with_profile(gtfs: &[u8], profile: viafold::AccessProfile) -> Engine {
    let mut options = BuildOptions::default();
    options.profile = profile;
    let net = build_from_bytes(STREETS, &[("city.zip", gtfs)], &options).unwrap();
    let graph = Engine::new(Network::from_bytes(&net.to_bytes()).unwrap()).unwrap();
    assert_eq!(graph.info().profile, profile.as_str());
    graph
}

#[test]
fn profiles_constrain_entrances_transfers_and_vehicles_together() {
    use viafold::AccessProfile::{Standard, StepFree, Wheelchair};
    for profile in [StepFree, Wheelchair] {
        let accessible = with_profile(FEED, profile);
        let path = accessible
            .network()
            .transit()
            .unwrap()
            .station_path("city", "N", "A", Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(path.seconds, 50);
        let mut trip = full_ride();
        for speed in [3.6, 1.8, 7.2, 3.6] {
            trip.limits.walk_kmh = speed;
            let ride = accessible.route(&trip).unwrap().unwrap();
            assert_eq!(ride.arrival_s, 31208);
            assert_steps(
                &ride,
                &[("north", 5), ("lift", 45), ("transfer", 245), ("exit", 7)],
            );
            assert_eq!(
                matrix(&accessible, speed),
                [Some(45), None, None, None, None]
            );
            let mut deadline = trip.clone();
            deadline.arrive_by = true;
            deadline.at_s = 31208;
            assert_eq!(
                accessible.route(&deadline).unwrap().unwrap().departure_s,
                28800 - 61 - 51
            );
            deadline.at_s -= 1;
            assert!(accessible.route(&deadline).unwrap().is_none());
        }
        let blocked = with_profile(include_bytes!("fixtures/pathway_blocked.zip"), profile);
        assert!(blocked.route(&full_ride()).unwrap().is_none());
        assert!(matrix(&blocked, 3.6).iter().all(Option::is_none));
    }
    let unknown = include_bytes!("fixtures/fixture.zip");
    for profile in [Standard, StepFree, Wheelchair] {
        let graph = with_profile(unknown, profile);
        assert_eq!(
            graph.route(&full_ride()).unwrap().is_some(),
            profile != Wheelchair
        );
        assert_eq!(matrix(&graph, 3.6)[0].is_some(), profile != Wheelchair);
    }
}

#[test]
fn trip_declarations_split_permissions_even_when_stop_sequences_match() {
    use viafold::AccessProfile::{Standard, StepFree, Wheelchair};
    for (profile, expected, minutes) in [
        (Standard, [("A:1", Some(false)), ("B:1", None)], 35),
        (StepFree, [("A:2", Some(true)), ("B:1", None)], 35),
        (Wheelchair, [("A:2", Some(true)), ("B:2", Some(true))], 45),
    ] {
        let graph = with_profile(include_bytes!("fixtures/vehicle_rules.zip"), profile);
        let ride = graph.route(&full_ride()).unwrap().unwrap();
        let actual: Vec<_> = ride
            .journey
            .legs
            .iter()
            .filter_map(|leg| {
                let viafold::Leg::Transit(ride) = leg else {
                    return None;
                };
                assert_eq!(ride.quality.wheelchair_boarding, Some(true));
                assert_eq!(ride.quality.wheelchair_alighting, Some(true));
                Some((
                    ride.trip.as_ref().unwrap().id.as_str(),
                    ride.quality.wheelchair_accessible,
                ))
            })
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(matrix(&graph, 3.6)[0], Some(minutes));
    }
}

fn assert_steps(ride: &viafold::Candidate, expected: &[(&str, u64)]) {
    let v = serde_json::to_value(ride).unwrap();
    let actual: Vec<_> = v["journey"]["legs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|leg| leg["type"] == "walk")
        .flat_map(|leg| leg["stationSteps"].as_array().into_iter().flatten())
        .map(|s| {
            (
                s["pathway"].as_str().unwrap(),
                s["seconds"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn indoor_junctions_without_positions_never_create_free_shortcuts() {
    let source = include_bytes!("fixtures/indoor.zip");
    let report = viafold::validate_gtfs(source).unwrap();
    assert_eq!((report.high, report.medium), (0, 0));
    let graph = build(source).unwrap();
    let path = |a: &str, b: &str, limit: Option<u64>| {
        let q = serde_json::from_value(
            serde_json::json!({"feed":"city","from":a,"to":b,"max_distance_mm":limit}),
        )
        .unwrap();
        graph
            .station_path(&q)
            .unwrap()
            .map(|p| serde_json::to_value(p).unwrap())
    };
    let mixed = path("N", "A", None).unwrap();
    assert_eq!(mixed["seconds"], 15);
    assert!(mixed["distance_mm"].is_null());
    assert_eq!(mixed["steps"][1]["time_source"], "stair_count");
    assert_eq!(mixed["steps"][1]["timed"], false);
    assert_eq!(path("N", "A", Some(50000)).unwrap()["seconds"], 50);
    assert!(path("G", "N", None).is_none());
    let gate = path("B", "O", None).unwrap();
    assert_eq!(gate["steps"][0]["time_source"], "minimum");
    assert_eq!(gate["seconds"], 1);
    let ride = graph.route(&full_ride()).unwrap().unwrap();
    assert!(ride.omitted_walk_shapes.contains(&0));
    assert_steps(
        &ride,
        &[("north", 5), ("stairs", 10), ("short", 30), ("exit", 1)],
    );
    assert_eq!(ride.arrival_s, 30602);
}

#[test]
fn rounding_a_platform_walk_can_change_the_next_boarding() {
    // At 1 m/s the 239.2 m passage takes 240 s. A 61 s boarding
    // margin then misses the first train by one second. A transfer
    // lower bound of 239 s cannot certify that departure.
    let net = with_profile(
        include_bytes!("fixtures/station_fractional.zip"),
        viafold::AccessProfile::Wheelchair,
    );
    for turns in [false, true] {
        let mut trip = full_ride();
        trip.policy.walk_intersections = turns;
        assert_eq!(matrix(&net, 3.6)[0], Some(45));
        let ride = net.route(&trip).unwrap().unwrap();
        assert_eq!(ride.arrival_s, 31208);
        let viafold::Leg::Walk(w) = &ride.journey.legs[2] else {
            panic!("missing walk")
        };
        assert_eq!(w.station_steps[0].seconds, 240);
        assert!(w.duration_seconds.unwrap() >= 240);
        trip.arrive_by = true;
        trip.at_s = 31207;
        assert!(net.route(&trip).unwrap().is_none());
    }
}

#[path = "stations/entrances.rs"]
mod entrances;
#[path = "stations/streets.rs"]
mod streets;
#[path = "stations/timing.rs"]
mod timing;
