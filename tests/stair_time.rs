//! Walking time on tagged OSM steps is independent of straight connectors
//! and of the operator's declared duration for a station pathway.
use serde_json::json;
use viafold::kernel::{BuildOptions, Network, build_from_bytes};
use viafold::{AccessProfile, Engine, RouteRequest};

fn graph(profile: AccessProfile) -> Network {
    let mut options = BuildOptions::default();
    options.profile = profile;
    build_from_bytes(
        include_bytes!("fixtures/barriers.osm.pbf"),
        &[("city.zip", include_bytes!("fixtures/fixture.zip"))],
        &options,
    )
    .unwrap()
}

fn run(profile: AccessProfile) -> Engine {
    Engine::new(Network::from_bytes(&graph(profile).to_bytes()).unwrap()).unwrap()
}

fn request(y: f64, factor: f64, turns: bool) -> RouteRequest {
    serde_json::from_value(json!({
        "date":20260715,"at_s":30000,"mode":"walk",
        "origin":[-77.0496,y],"destination":[-77.0486,y],
        "policy":{"walk_intersections":turns,"stairs_time_factor":factor}
    }))
    .unwrap()
}

fn seconds(net: &Engine, q: &RouteRequest) -> u32 {
    let route = net.route(q).unwrap().unwrap();
    route.arrival_s - route.departure_s
}

#[test]
fn charge_the_traversed_section_of_a_flight_in_both_directions() {
    let engine = run(AccessProfile::Standard);
    for turns in [false, true] {
        let normal = seconds(&engine, &request(38.901, 1., turns));
        for factor in [1.5, 3.] {
            let mut q = request(38.901, factor, turns);
            let scaled = seconds(&engine, &q);
            assert!((f64::from(scaled) - factor * f64::from(normal)).abs() < 3.);
            std::mem::swap(&mut q.origin, &mut q.destination);
            assert_eq!(seconds(&engine, &q), scaled);
            q.arrive_by = true;
            let ans = engine.route(&q).unwrap().unwrap();
            assert_eq!(ans.departure_s + scaled, q.at_s);
            assert_eq!(
                seconds(&engine, &request(38.9, factor, turns)),
                seconds(&engine, &request(38.9, 1., turns))
            );
        }
        let offset = seconds(&engine, &request(38.9011, 3., turns));
        let on = seconds(&engine, &request(38.901, 3., turns));
        assert!((21..=24).contains(&(offset - on)));
    }
}

#[test]
fn route_around_a_costly_flight_and_share_the_same_deadlines_in_journey_matrices() {
    use viafold::JourneyCell;
    let engine = run(AccessProfile::Standard);
    assert!(engine.info().osm_stairs);
    for turns in [false, true] {
        let q = |factor: f64| -> RouteRequest {
            serde_json::from_value(json!({
                "date":20260715,"at_s":30000,"mode":"walk",
                "origin":[-77.05,38.901],"destination":[-77.042,38.901],
                "policy":{"walk_intersections":turns,"stairs_time_factor":factor}
            }))
            .unwrap()
        };
        let fast = seconds(&engine, &q(1.));
        let slow = seconds(&engine, &q(3.));
        assert!(slow > fast + 150 && slow < 2 * fast);
        assert_eq!(fast, seconds(&engine, &q(1.)));
        for arrive in [false, true] {
            let matrix = serde_json::from_value(json!({
                "date":20260715,"at_s":[30000,30117],"mode":"walk","arrive_by":arrive,
                "origins":[[-77.05,38.901]],"destinations":[[-77.042,38.901]],
                "policy":{"walk_intersections":turns,"stairs_time_factor":3.}
            }))
            .unwrap();
            let mut rows = 0;
            engine
                .journey_matrix(&matrix, |row| {
                    let [
                        JourneyCell::Found {
                            departure_s,
                            arrival_s,
                            duration_s,
                            walking_s,
                            ..
                        },
                    ] = row.cells
                    else {
                        panic!("missing walk")
                    };
                    assert_eq!((*duration_s, *walking_s), (slow, slow));
                    assert_eq!(if arrive { *arrival_s } else { *departure_s }, row.at_s);
                    rows += 1;
                    Ok(())
                })
                .unwrap();
            assert_eq!(rows, 2);
        }
    }
}

#[test]
fn both_platform_search_directions_charge_only_the_partial_flight() {
    let net = run(AccessProfile::Standard);
    for direction in ["to_stops", "from_stops"] {
        for turns in [false, true] {
            let seconds = |factor: f64, minutes: u32| {
                let q = serde_json::from_value(json!({
                    "point":[-77.0496,38.901],"direction":direction,"walk_minutes":minutes,
                    "walk_intersections":turns,"stairs_time_factor":factor
                }))
                .unwrap();
                net.stop_access(&q)
                    .unwrap()
                    .stops
                    .iter()
                    .find(|x| x.id == "A")
                    .map(|x| x.seconds)
            };
            let regular = seconds(1., 3).unwrap();
            let slow = seconds(3., 5).unwrap();
            assert!(
                (67..=72).contains(&(slow - regular)),
                "{direction} {turns}: {regular} {slow}"
            );
            assert!(seconds(3., 3).is_none());
        }
    }
}

#[test]
fn preserve_step_free_exclusions_and_declared_station_durations() {
    for profile in [AccessProfile::StepFree, AccessProfile::Wheelchair] {
        let net = run(profile);
        let a = request(38.901, 1., true);
        let b = request(38.901, 3., true);
        assert_eq!(seconds(&net, &a), seconds(&net, &b));
    }
    let net = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("city.zip", include_bytes!("fixtures/pathways.zip"))],
            &Default::default(),
        )
        .unwrap(),
    )
    .unwrap();
    let access = |factor: f64| {
        let q = serde_json::from_value(
            json!({"point":[-77.05,38.9],"walk_minutes":1,"stairs_time_factor":factor}),
        )
        .unwrap();
        net.stop_access(&q).unwrap().stops[0].seconds
    };
    assert_eq!((access(1.), access(3.)), (16, 16));
}

#[test]
fn fail_before_projection_on_invalid_inputs_or_graphs_without_step_data() {
    let mut net = graph(AccessProfile::Standard);
    net.set_note("viafold.osm_stairs", "0");
    let engine = Engine::new(Network::from_bytes(&net.to_bytes()).unwrap()).unwrap();
    assert!(!engine.info().osm_stairs);
    let mut q = request(38.901, 1., true);
    assert!(engine.route(&q).unwrap().is_some());
    q.policy.stairs_time_factor = 3.;
    assert!(engine.route(&q).unwrap_err().contains("rebuild"));
    let engine = run(AccessProfile::Standard);
    q.origin = viafold::Coordinate::new(0., 0.);
    for invalid in [0., -1., 0.99999, 10.01, f64::INFINITY, f64::NAN] {
        q.policy.stairs_time_factor = invalid;
        assert!(engine.route(&q).unwrap_err().contains("stairs_time_factor"));
    }
    q.policy.stairs_time_factor = 3.;
    q.mode = viafold::TravelMode::Drive;
    assert!(engine.route(&q).unwrap_err().contains("mode"));
    let m = serde_json::from_value(json!({
        "date":20260715,"at_s":[30000],"mode":"walk",
        "origins":[[0,0]],"destinations":[[0,0]],
        "policy":{"stairs_time_factor":0.8}
    }))
    .unwrap();
    assert!(
        engine
            .journey_matrix(&m, |_| panic!("invalid matrix"))
            .is_err()
    );
}

#[test]
fn replay_the_stair_transfer_before_selecting_a_trip_or_a_deadline() {
    let graph = build_from_bytes(
        include_bytes!("fixtures/barriers.osm.pbf"),
        &[("city.zip", include_bytes!("fixtures/stair_transfer.zip"))],
        &Default::default(),
    )
    .unwrap();
    let engine = Engine::new(Network::from_bytes(&graph.to_bytes()).unwrap()).unwrap();
    for turns in [false, true] {
        for factor in [1., 2., 1.] {
            let mut query: RouteRequest = serde_json::from_value(json!({
                "date":20260715,"at_s":28500,
                "origin":[-77.05,38.9],"destination":[-77.03,38.91],
                "limits":{"walk_minutes":8,"trip_minutes":60,"rides":2},
                "policy":{"walk_intersections":turns,"stairs_time_factor":factor}
            }))
            .unwrap();
            let route = engine.route(&query).unwrap().unwrap();
            let clock = if factor == 1. { 30601 } else { 31201 };
            assert_eq!(route.arrival_s, clock);
            let viafold::Leg::Walk(w) = &route.journey.legs[2] else {
                panic!("missing transfer")
            };
            let t = w.duration_seconds.unwrap();
            assert!(if factor == 1. {
                (170..=190).contains(&t)
            } else {
                (340..=370).contains(&t)
            });
            query.arrive_by = true;
            query.at_s = 30601;
            assert_eq!(engine.route(&query).unwrap().is_some(), factor == 1.);
            query.at_s = clock;
            let deadline = engine.route(&query).unwrap().unwrap();
            query.arrive_by = false;
            query.at_s = deadline.departure_s + 1;
            assert!(
                engine
                    .route(&query)
                    .unwrap()
                    .is_none_or(|r| r.arrival_s > clock)
            );
            query.limits.walk_minutes = 5;
            query.at_s = 28500;
            assert_eq!(engine.route(&query).unwrap().is_some(), factor == 1.);
        }
    }
}

#[test]
fn a_small_stair_surcharge_cannot_shorten_a_trip_by_a_rounding_second() {
    // At 1.13 km/h the ordinary model uses a truncated integer speed
    // along the same edge and a prorated full edge for reverse egress.
    let engine = run(AccessProfile::Standard);
    for turns in [false, true] {
        let mut last = (0, 0);
        for factor in [1., 1.00001, 1.1, 1.5, 2., 3.] {
            let mut q = request(38.901, factor, turns);
            q.limits.walk_kmh = 1.13;
            q.origin = viafold::Coordinate::new(-77.04978, 38.901);
            q.destination = viafold::Coordinate::new(-77.04999, 38.901);
            let reach = serde_json::from_value(json!({
                "point":[-77.04942,38.901],"direction":"from_stops","walk_kmh":1.13,
                "walk_intersections":turns,"stairs_time_factor":factor
            }))
            .unwrap();
            let time = engine
                .stop_access(&reach)
                .unwrap()
                .stops
                .iter()
                .find(|x| x.id == "A")
                .unwrap()
                .seconds;
            let direct = seconds(&engine, &q);
            assert!(
                time >= last.0 && direct >= last.1,
                "{factor}: {time} {direct} vs {last:?}"
            );
            last = (time, direct);
        }
    }
}
