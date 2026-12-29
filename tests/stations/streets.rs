//! Street components are filtered before station links are drawn.
use super::*;
use viafold::{AccessProfile, StopAccessRequest, StopDirection, kernel::street_edges};

const ISLANDS: &[u8] = include_bytes!("../fixtures/station_islands.osm.pbf");
const OFFSET: &[u8] = include_bytes!("../fixtures/station_entrances.zip");

fn build_stations(map: &[u8], feed: &[u8], profile: AccessProfile) -> Network {
    let mut options = BuildOptions::default();
    options.profile = profile;
    build_from_bytes(map, &[("city.zip", feed)], &options).unwrap()
}

#[test]
fn link_entrances_after_removing_small_pedestrian_components_for_the_profile() {
    use AccessProfile::{Standard, StepFree, Wheelchair};
    for profile in [Standard, StepFree, Wheelchair] {
        let graph = build_stations(ISLANDS, OFFSET, profile);
        let saved = graph.to_bytes();
        let control = with_profile(OFFSET, profile);
        for graph in [graph, Network::from_bytes(&saved).unwrap()] {
            let edges = street_edges(&graph);
            let usable = |ids: std::ops::RangeInclusive<i64>| {
                (0..edges.len())
                    .filter(|&i| ids.contains(&edges.osm_id(i)) && edges.walk(i))
                    .count()
            };
            // Both islands are closer to their doors than any grid
            // street. Only the north island reaches 40 vertices, and
            // only if the final flight of steps is permitted.
            assert_eq!(usable(202..=240), if profile == Standard { 78 } else { 0 });
            assert_eq!(usable(302..=339), 0);
            let engine = Engine::new(graph).unwrap();
            let q = full_ride();
            let mut gate =
                StopAccessRequest::new(viafold::Coordinate::new(-77.04960031, 38.90012073));
            gate.exact_entrances = true;
            gate.walk_minutes = 5;
            let at_door = engine.stop_access(&gate).unwrap();
            assert_eq!(at_door.matched, 1);
            assert!(at_door.stops[0].at_entrance);
            assert_eq!(
                at_door.stops[0].seconds,
                if profile == Standard { 15 } else { 50 }
            );
            assert_eq!(at_door.snap.unwrap().gap_m < 0.1, profile == Standard);
            gate.direction = StopDirection::FromStops;
            assert!(engine.stop_access(&gate).unwrap().stops.is_empty());
            for (point, direction, platform) in [
                (q.origin, StopDirection::ToStops, "A"),
                (q.destination, StopDirection::FromStops, "B"),
            ] {
                let mut walk = StopAccessRequest::new(point);
                walk.direction = direction;
                walk.walk_minutes = 5;
                walk.walk_kmh = 3.6;
                let expected = control.stop_access(&walk).unwrap();
                assert_eq!(expected.matched, 1);
                assert_eq!(expected.stops[0].id, platform);
                let actual = engine.stop_access(&walk).unwrap();
                if platform == "A" && profile == Standard {
                    assert!(actual.stops.is_empty());
                } else {
                    assert_eq!(
                        serde_json::to_value(actual).unwrap(),
                        serde_json::to_value(expected).unwrap()
                    );
                }
            }
            check_street_connection(&engine, &control, profile);
        }
    }
}

fn check_street_connection(engine: &Engine, control: &Engine, profile: AccessProfile) {
    let mut q = full_ride();
    q.policy.board_slack_s = 0;
    q.limits.walk_kmh = 3.6;
    q.arrive_by = true;
    q.at_s = 31_400;
    let baseline = control.route(&q).unwrap().unwrap();
    let latest = baseline.departure_s;
    let end = baseline.arrival_s;
    for (reverse, at, found) in [
        (false, latest - 1, true),
        (false, latest, true),
        (false, latest + 1, false),
        (true, end - 1, false),
        (true, end, true),
        (true, end + 1, true),
    ] {
        q.arrive_by = reverse;
        q.at_s = at;
        let expected = control.route(&q).unwrap();
        assert_eq!(expected.is_some(), found);
        let actual = engine.route(&q).unwrap();
        if profile == AccessProfile::Standard {
            assert!(actual.is_none());
        } else {
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }
    }
}

// The path bends beside the exit at a different level. Never infer a
// connection to a tunnel or covered way from the coordinate alone.
#[test]
fn a_walk_through_a_tunnel_does_not_make_it_an_entrance() {
    const OUTDOOR: &[u8] = include_bytes!("../fixtures/station_street_transfer.zip");
    let report = viafold::validate_gtfs(OUTDOOR).unwrap();
    assert_eq!((report.high, report.medium), (0, 0));
    for (map, exposed) in [
        (
            include_bytes!("../fixtures/station_surface.osm.pbf").as_slice(),
            true,
        ),
        (include_bytes!("../fixtures/station_tunnel.osm.pbf"), false),
        (include_bytes!("../fixtures/station_covered.osm.pbf"), false),
    ] {
        let graph = build_stations(map, OUTDOOR, AccessProfile::Standard);
        let saved = graph.to_bytes();
        for graph in [graph, Network::from_bytes(&saved).unwrap()] {
            let edges = street_edges(&graph);
            let mut approach = (0..edges.len()).filter(|&i| (301..=302).contains(&edges.osm_id(i)));
            assert_eq!(approach.clone().count(), 4);
            assert!(approach.all(|i| edges.walk(i)));
            let engine = Engine::new(graph).unwrap();
            check_approach(&engine, exposed);
            check_outdoor_change(&engine, if exposed { 232 } else { 158 });
        }
    }
}

fn check_approach(engine: &Engine, exposed: bool) {
    use viafold::{Coordinate, TravelMode};
    let mut walk = StopAccessRequest::new(Coordinate::new(-77.0396, 38.90504));
    walk.direction = StopDirection::FromStops;
    walk.walk_minutes = 5;
    walk.walk_kmh = 3.6;
    let stop = engine.stop_access(&walk).unwrap();
    let gap = stop.snap.unwrap().gap_m;
    assert!(if exposed {
        gap < 0.02
    } else {
        (4.4..4.5).contains(&gap)
    });
    assert_eq!(stop.stops[0].id, "H:1");
    assert_eq!(stop.stops[0].seconds, if exposed { 7 } else { 15 });
    walk.exact_entrances = true;
    let at_door = engine.stop_access(&walk).unwrap();
    assert!(at_door.stops[0].at_entrance);
    assert_eq!(at_door.stops[0].seconds, 6);

    let mut q = full_ride();
    q.origin = Coordinate::new(-77.04, 38.905);
    q.destination = Coordinate::new(-77.0393, 38.9056);
    q.limits.walk_kmh = 3.6;
    q.mode = TravelMode::Walk;
    for _ in 0..2 {
        let through = engine.route(&q).unwrap().unwrap();
        // Both directed segments total 102.302 m. Staying on the grid
        // and walking back from the north would take over 180 seconds.
        assert!((102..=103).contains(&(through.arrival_s - through.departure_s)));
        std::mem::swap(&mut q.origin, &mut q.destination);
    }
}

fn check_outdoor_change(engine: &Engine, walk_s: u16) {
    let mut q = full_ride();
    q.policy.board_slack_s = 0;
    q.policy.walk_intersections = true;
    q.policy.exact_entrances = true;
    q.policy.pathway_timing = viafold::PathwayTiming::Otp;
    q.limits.walk_kmh = 3.6;
    // The first connection has 300 seconds. One more second than
    // the available margin requires the next vehicle ten minutes later.
    for slack in [299 - walk_s, 300 - walk_s, 301 - walk_s] {
        q.policy.transfer_slack_s = slack;
        let end = if slack + walk_s <= 300 {
            30_607
        } else {
            31_207
        };
        for (reverse, at, found) in [
            (false, 28_784, true),
            (false, 28_785, true),
            (false, 28_786, false),
            (true, end - 1, false),
            (true, end, true),
            (true, end + 1, true),
        ] {
            q.arrive_by = reverse;
            q.at_s = at;
            let ans = engine.route(&q).unwrap();
            assert_eq!(
                ans.is_some(),
                found,
                "slack={slack} at={at} reverse={reverse}"
            );
            let Some(ride) = ans else { continue };
            assert_eq!(ride.departure_s, if reverse { 28_785 } else { at });
            assert_eq!(ride.arrival_s, end);
            let viafold::Leg::Walk(change) = &ride.journey.legs[2] else {
                panic!("expected change")
            };
            assert_eq!(change.duration_seconds, Some(walk_s.into()));
            assert_steps(
                &ride,
                &[
                    ("north", 5),
                    ("stairs", 10),
                    ("out", 6),
                    ("in", 9),
                    ("exit", 7),
                ],
            );
        }
    }
}
