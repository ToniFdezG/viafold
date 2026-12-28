//! Street reachability must explain the walk in a scheduled itinerary.
use serde_json::json;
use viafold::kernel::{BuildOptions, Network, build_from_bytes};
use viafold::{
    AccessProfile, CancelToken, Coordinate, Engine, StopAccessRequest, StopAccessStatus,
    StopDirection,
};

const GRID: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const SIMPLE: &[u8] = include_bytes!("fixtures/fixture.zip");

fn network(feeds: &[(&str, &[u8])], profile: AccessProfile) -> Engine {
    let mut options = BuildOptions::default();
    options.profile = profile;
    let graph = build_from_bytes(GRID, feeds, &options).unwrap();
    Engine::new(Network::from_bytes(&graph.to_bytes()).unwrap()).unwrap()
}

fn query(x: f64, y: f64) -> StopAccessRequest {
    serde_json::from_value(json!({"point":[x,y],"walk_minutes":1})).unwrap()
}

#[test]
fn directional_walks_include_the_last_permitted_second() {
    let net = network(&[("line.zip", SIMPLE)], AccessProfile::Standard);
    for (access, egress, seconds) in [
        (-77.04932, -77.03068, 59),
        (-77.04931, -77.03069, 60),
        (-77.04930, -77.03070, 61),
    ] {
        for turns in [false, true] {
            for (mut q, direction, expected, name) in [
                (query(access, 38.9), StopDirection::ToStops, "A", "Alpha"),
                (query(egress, 38.91), StopDirection::FromStops, "B", "Bravo"),
            ] {
                q.direction = direction;
                q.walk_intersections = turns;
                let result = net.stop_access(&q).unwrap();
                assert_eq!(result.status, StopAccessStatus::Connected);
                assert!(result.snap.is_some());
                assert_eq!(result.matched, usize::from(seconds <= 60));
                assert!(!result.truncated);
                q.walk_minutes = 2;
                let result = net.stop_access(&q).unwrap();
                let [target] = &result.stops[..] else {
                    panic!("expected exactly one platform")
                };
                assert_eq!(
                    (target.feed, target.id, target.name),
                    ("line", expected, Some(name))
                );
                assert_eq!(target.seconds, seconds);
                assert_eq!(target.allowance_s, 0);
                assert!(!target.mapped_station);
                assert_eq!(target.wheelchair_boarding, None);
            }
        }
    }
}

#[test]
fn indoor_direction_and_profile_change_access_to_a_platform() {
    let paths = include_bytes!("fixtures/pathways.zip");
    for (profile, seconds) in [
        (AccessProfile::Standard, 16),
        (AccessProfile::StepFree, 51),
        (AccessProfile::Wheelchair, 51),
    ] {
        let net = network(&[("city.zip", paths)], profile);
        let mut q = query(-77.05, 38.9);
        q.subway_access_s = 120;
        let result = net.stop_access(&q).unwrap();
        let [a] = &result.stops[..] else {
            panic!("expected one boarding platform")
        };
        assert_eq!((a.id, a.seconds, a.allowance_s), ("A", seconds, 0));
        assert!(a.mapped_station);
        assert_eq!(a.wheelchair_boarding, Some(true));
        q.direction = StopDirection::FromStops;
        assert!(net.stop_access(&q).unwrap().stops.is_empty());
        q.point = Coordinate::new(-77.03, 38.91);
        let last = net.stop_access(&q).unwrap();
        assert_eq!(last.stops[0].seconds, 8);
    }
}

#[test]
fn charge_the_allowance_once_and_apply_the_limit_to_the_total() {
    let net = network(
        &[("metro.zip", include_bytes!("fixtures/evidence.zip"))],
        AccessProfile::Standard,
    );
    let mut q = query(-77.05, 38.901);
    q.subway_access_s = 120;
    q.walk_minutes = 2;
    assert!(
        !net.stop_access(&q)
            .unwrap()
            .stops
            .iter()
            .any(|s| s.id == "M")
    );
    q.walk_minutes = 3;
    let results = net.stop_access(&q).unwrap();
    let m = results.stops.iter().find(|s| s.id == "M").unwrap();
    assert_eq!((m.seconds, m.allowance_s), (121, 120));
}

#[test]
fn the_result_cap_never_truncates_search_or_breaks_ties() {
    let net = network(
        &[("line.zip", include_bytes!("fixtures/crowded.zip"))],
        AccessProfile::Standard,
    );
    let mut q = query(-77.05, 38.901);
    q.walk_minutes = 5;
    q.max_results = 4096;
    let all = net.stop_access(&q).unwrap();
    assert!(all.matched > 201);
    assert_eq!(all.stops.len(), all.matched);
    assert_eq!(all.stops.last().unwrap().id, "A");
    assert!(!all.truncated);
    let keys = |r: &viafold::StopAccess| {
        r.stops
            .iter()
            .map(|s| (s.seconds, s.id.to_owned()))
            .collect::<Vec<_>>()
    };
    let full = keys(&all);
    assert!(full.windows(2).all(|p| p[0] < p[1]));
    for cap in [1, 10, 17, 100, 200, all.matched - 1, all.matched] {
        q.max_results = cap;
        let limited = net.stop_access(&q).unwrap();
        assert_eq!(limited.truncated, cap < all.matched);
        assert_eq!(limited.matched, all.matched);
        assert_eq!(keys(&limited), full[..cap]);
    }
}

#[test]
fn preserve_scoped_stop_ids_and_unicode_without_listing_parent_stations() {
    let line = include_bytes!("fixtures/crowded.zip");
    let net = network(&[("z.zip", line), ("a.zip", line)], AccessProfile::Standard);
    let q = query(-77.04, 38.905);
    let result = net.stop_access(&q).unwrap();
    let ids: Vec<_> = result
        .stops
        .iter()
        .map(|s| (s.feed, s.id, s.name))
        .collect();
    assert_eq!(ids, [("a", "H:1", Some("駅")), ("z", "H:1", Some("駅"))]);
}

#[test]
fn distinguish_missing_streets_snap_limits_and_no_stops() {
    let net = network(&[("line.zip", SIMPLE)], AccessProfile::Standard);
    let mut q = query(0., 0.);
    let outside = net.stop_access(&q).unwrap();
    assert_eq!(outside.status, StopAccessStatus::Unlinked);
    assert!(outside.stops.is_empty() && outside.snap.is_none());
    q.point = Coordinate::new(-77.049, 38.9005);
    q.max_snap_m = Some(0.);
    let denied = net.stop_access(&q).unwrap();
    assert_eq!(denied.status, StopAccessStatus::BeyondLimit);
    assert!(denied.stops.is_empty());
    let gap = denied.snap.unwrap().gap_m;
    assert!(gap > 1.);
    q.max_snap_m = Some(gap);
    let accepted = net.stop_access(&q).unwrap();
    assert_eq!(accepted.status, StopAccessStatus::Connected);
    assert_eq!(accepted.matched, 0);
}

#[test]
fn invalid_inputs_and_cancellation_do_not_report_empty_successes() {
    let net = network(&[("line.zip", SIMPLE)], AccessProfile::Standard);
    let streets = network(&[], AccessProfile::Standard);
    let q = query(-77.05, 38.9);
    assert!(streets.stop_access(&q).is_err());
    let token = CancelToken::new();
    token.cancel();
    assert!(
        net.stop_access_with_cancel(&q, &token)
            .unwrap_err()
            .contains("cancelled")
    );
    assert_eq!(net.stop_access(&q).unwrap().matched, 1);
    for extra in [
        json!({"point":[-181,0]}),
        json!({"point":[0,91]}),
        json!({"max_snap_m":1601}),
        json!({"max_results":0}),
        json!({"max_results":4097}),
        json!({"walk_kmh":0.0}),
        json!({"walk_kmh":12.1}),
        json!({"walk_minutes":241}),
        json!({"walk_minutes":0}),
    ] {
        let mut v = json!({"point":[0.,0.]});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let invalid = serde_json::from_value(v).unwrap();
        assert!(net.stop_access(&invalid).is_err());
    }
    for bad in [
        json!({"at_s":100,"point":[0,0]}),
        json!({"direction":"sideways","point":[0,0]}),
        json!({}),
    ] {
        assert!(serde_json::from_value::<StopAccessRequest>(bad).is_err());
    }
}

#[test]
fn connector_time_is_visible_for_both_ends_even_without_geometry() {
    let net = network(&[("line.zip", SIMPLE)], AccessProfile::Standard);
    // Both points project on the south edge. The perpendicular distances
    // are 0.000123 and 0.000237 degrees, chosen off whole seconds.
    let a = Coordinate::new(-77.0496, 38.899877);
    let b = Coordinate::new(-77.0490, 38.899763);
    for mode in ["walk", "bike", "drive"] {
        for turns in [false, true] {
            for speed in [1.8, 3.6, 4.7] {
                let mut q: viafold::RouteRequest = serde_json::from_value(json!({
                    "mode":mode,"date":20260715,"at_s":28500,"origin":a,"destination":b,
                    "limits":{"walk_kmh":speed},"policy":{"walk_intersections":turns}
                }))
                .unwrap();
                let result = net.route(&q).unwrap().unwrap();
                let sources = result.snaps;
                let [a_ms, b_ms] = sources.map(|s| s.connector_ms.unwrap());
                assert!(a_ms > 0 && b_ms > a_ms);
                if mode != "walk" || !turns {
                    assert_eq!((a_ms % 1000, b_ms % 1000), (0, 0));
                } else {
                    assert_ne!(a_ms % 1000, 0);
                }
                for (idx, point) in [a, b].into_iter().enumerate() {
                    let mut lookup = StopAccessRequest::new(point);
                    lookup.walk_intersections = mode == "walk" && turns;
                    lookup.walk_kmh = speed;
                    let connected = net.stop_access(&lookup).unwrap();
                    assert_eq!(
                        connected.snap.unwrap().connector_ms,
                        sources[idx].connector_ms
                    );
                    lookup.max_snap_m = Some(0.);
                    let rejected = net.stop_access(&lookup).unwrap();
                    assert_eq!(rejected.status, StopAccessStatus::BeyondLimit);
                    assert_eq!(
                        rejected.snap.unwrap().connector_ms,
                        sources[idx].connector_ms
                    );
                }
                // Compare with the same trip between the street projections.
                q.origin = sources[0].street;
                q.destination = sources[1].street;
                let projected = net.route(&q).unwrap().unwrap();
                let diff = (result.arrival_s as i64 - projected.arrival_s as i64) * 1000;
                let residual = (diff - i64::from(a_ms + b_ms)).abs();
                if turns && mode == "walk" {
                    assert!(residual < 1000);
                } else {
                    assert_eq!(residual, 0);
                }
            }
        }
    }
    let raw = net
        .snap(&viafold::SnapRequest {
            mode: viafold::TravelMode::Walk,
            points: vec![a, b],
        })
        .unwrap();
    assert!(raw.iter().all(|s| s.unwrap().connector_ms.is_none()));
    let wire = serde_json::to_value(raw).unwrap();
    assert!(wire[0].get("connector_ms").is_none());
}
