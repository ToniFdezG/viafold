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
