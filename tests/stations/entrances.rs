//! A passenger at a mapped entrance can start on the directed station graph.
use super::*;
use viafold::{AccessProfile, Coordinate, Leg, StopAccessRequest, StopDirection};

const OFFSET: &[u8] = include_bytes!("../fixtures/station_entrances.zip");
const NORTH: Coordinate = Coordinate::new(-77.04960031, 38.90012073);
const EXIT: Coordinate = Coordinate::new(-77.03050031, 38.90987133);

fn request() -> viafold::RouteRequest {
    serde_json::from_str(
        r#"{
          "origin":[-77.05,38.9],"destination":[-77.03,38.91],
          "at_s":28724,"date":20260715,
          "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2},
          "policy":{"exact_entrances":true}
        }"#,
    )
    .unwrap()
}

#[test]
fn enter_and_exit_on_the_pathways_without_a_round_trip_to_the_street() {
    let net = build(FEED).unwrap();
    let mut baseline = full_ride();
    baseline.at_s = 28724;
    assert!(net.route(&baseline).unwrap().is_none());
    let mut q = request();
    for (arrive_by, at, found) in [
        (false, 28723, true),
        (false, 28724, true),
        (false, 28725, false),
        (true, 30606, false),
        (true, 30607, true),
        (true, 30608, true),
    ] {
        q.arrive_by = arrive_by;
        q.at_s = at;
        let candidate = net.route(&q).unwrap();
        assert_eq!(candidate.is_some(), found, "{arrive_by} {at}");
        let Some(ride) = candidate else { continue };
        assert_eq!(ride.arrival_s, 30607);
        if arrive_by {
            assert_eq!(ride.departure_s, 28724);
        }
        let walks: Vec<_> = ride
            .journey
            .legs
            .iter()
            .filter_map(|l| match l {
                Leg::Walk(w) => w.duration_seconds,
                _ => None,
            })
            .collect();
        assert_eq!(walks, [15, 30, 7]);
        assert_steps(
            &ride,
            &[("north", 5), ("stairs", 10), ("short", 30), ("exit", 7)],
        );
    }
    assert!(net.route(&baseline).unwrap().is_none());
}

#[test]
fn a_coordinate_match_does_not_skip_stairs_or_reverse_an_exit_gate() {
    for (profile, seconds) in [
        (AccessProfile::Standard, 15),
        (AccessProfile::StepFree, 50),
        (AccessProfile::Wheelchair, 50),
    ] {
        let net = with_profile(FEED, profile);
        let mut q: StopAccessRequest =
            serde_json::from_str(r#"{"point":[-77.05,38.9],"exact_entrances":true}"#).unwrap();
        let result = net.stop_access(&q).unwrap();
        assert_eq!(result.stops.len(), 1);
        assert!(result.stops[0].at_entrance);
        assert_eq!(result.stops[0].seconds, seconds);
        q.direction = StopDirection::FromStops;
        assert!(net.stop_access(&q).unwrap().stops.is_empty());
        q.point = Coordinate::new(-77.03, 38.91);
        assert_eq!(net.stop_access(&q).unwrap().stops[0].seconds, 7);
        q.direction = StopDirection::ToStops;
        assert!(net.stop_access(&q).unwrap().stops.is_empty());
    }
}

#[test]
fn distant_street_projections_are_diagnostic_only_on_a_direct_station_walk() {
    let net = build(OFFSET).unwrap();
    let mut q = request();
    q.origin = NORTH;
    q.destination = EXIT;
    for turns in [false, true] {
        q.policy.walk_intersections = turns;
        for timing in [viafold::PathwayTiming::PerStep, viafold::PathwayTiming::Otp] {
            q.policy.pathway_timing = timing;
            let ride = net.route(&q).unwrap().unwrap();
            assert_eq!(ride.arrival_s, 30607);
            for (end, leg, point) in [(0, 0, NORTH), (1, 4, EXIT)] {
                let snap = ride.snaps[end];
                assert!(snap.at_entrance && snap.gap_m > 5.);
                assert_eq!(snap.connector_ms, Some(0));
                let Leg::Walk(walk) = &ride.journey.legs[leg] else {
                    panic!("expected walk")
                };
                assert!(walk.endpoint_connector.is_none());
                let shape = &walk.geometry.as_ref().unwrap().coordinates;
                let p = if end == 0 {
                    shape[0]
                } else {
                    *shape.last().unwrap()
                };
                assert!((p.longitude() - point.longitude()).abs() < 1e-7);
                assert!((p.latitude() - point.latitude()).abs() < 1e-7);
                assert!(!shape.contains(&snap.street));
            }
        }
    }
    q.limits.max_snap_m = Some(1.);
    assert!(net.route(&q).unwrap().is_none());
    let mut access = StopAccessRequest::new(NORTH);
    access.exact_entrances = true;
    access.max_snap_m = Some(1.);
    assert_eq!(
        net.stop_access(&access).unwrap().status,
        viafold::StopAccessStatus::BeyondLimit
    );
}

#[test]
fn a_shared_projection_is_not_an_exact_entrance_or_an_indoor_platform() {
    let net = build(OFFSET).unwrap();
    let near = Coordinate::new(NORTH.longitude().next_up(), NORTH.latitude());
    let mut q = StopAccessRequest::new(NORTH);
    q.walk_minutes = 5;
    let regular = net.stop_access(&q).unwrap();
    let snap = regular.snap.unwrap();
    assert!(regular.stops[0].seconds > 15);
    for (point, enabled, direct) in [
        (NORTH, true, true),
        (near, true, false),
        (NORTH, false, false),
        (NORTH, true, true),
    ] {
        q.point = point;
        q.exact_entrances = enabled;
        let result = net.stop_access(&q).unwrap();
        let a = &result.stops[0];
        assert_eq!(result.snap.unwrap().street, snap.street);
        assert_eq!(a.at_entrance, direct);
        assert_eq!(
            a.seconds,
            if direct { 15 } else { regular.stops[0].seconds }
        );
    }
    q.point = full_ride().origin;
    let result = net.stop_access(&q).unwrap();
    assert!(!result.stops[0].at_entrance);
    assert!(result.stops[0].seconds > 15);
}

#[test]
fn overlapping_entrances_remain_feed_scoped_and_limits_follow_the_search() {
    let graph = build_from_bytes(
        STREETS,
        &[("z.zip", OFFSET), ("a.zip", OFFSET)],
        &BuildOptions::default(),
    )
    .unwrap();
    let saved = graph.to_bytes();
    for graph in [graph, Network::from_bytes(&saved).unwrap()] {
        let net = Engine::new(graph).unwrap();
        let mut q = StopAccessRequest::new(NORTH);
        q.exact_entrances = true;
        q.max_results = 1;
        let result = net.stop_access(&q).unwrap();
        assert!(result.truncated && result.matched == 2);
        assert_eq!(result.stops[0].feed, "a");
        q.max_results = 2;
        let both = net.stop_access(&q).unwrap();
        assert_eq!(both.stops[1].feed, "z");
        assert!(both.stops.iter().all(|s| s.at_entrance && s.seconds == 15));
        assert_eq!(net.network().to_bytes(), saved);
    }
}

#[test]
fn matching_a_gate_does_not_override_its_profile_or_change_direct_walking() {
    let net = with_profile(
        include_bytes!("../fixtures/pathway_blocked.zip"),
        AccessProfile::Wheelchair,
    );
    let mut q = full_ride();
    q.policy.exact_entrances = true;
    assert!(net.route(&q).unwrap().is_none());
    let mut access = StopAccessRequest::new(q.origin);
    access.exact_entrances = true;
    assert!(net.stop_access(&access).unwrap().stops.is_empty());
    for mode in [
        viafold::TravelMode::Walk,
        viafold::TravelMode::Bike,
        viafold::TravelMode::Drive,
    ] {
        q.mode = mode;
        assert!(net.route(&q).unwrap_err().contains("exact_entrances"));
    }

    let net = build(OFFSET).unwrap();
    let mut q = full_ride();
    q.origin = NORTH;
    q.destination = Coordinate::new(-77.049, 38.9);
    let usual = net.route(&q).unwrap().unwrap();
    assert_eq!(usual.journey.boardings, 0);
    q.policy.exact_entrances = true;
    let same = net.route(&q).unwrap().unwrap();
    assert_eq!(
        serde_json::to_value(same).unwrap(),
        serde_json::to_value(usual).unwrap()
    );
}
