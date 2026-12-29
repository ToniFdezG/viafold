//! Timing controls share the same graph and respect its access profile.
use super::*;

#[test]
fn station_change_respects_the_last_second_of_a_published_minimum() {
    use viafold::TransferSlackMode::{AfterMinimum, AfterWalk};

    // Arrive at 08:10. The escalator takes 30 s, the minimum is 240 s
    // and the next two departures are at 08:15 and 08:25.
    for (mode, margin, arrival) in [
        (AfterMinimum, 59, 30608),
        (AfterMinimum, 60, 30608),
        (AfterMinimum, 61, 31208),
        (AfterWalk, 61, 30608),
    ] {
        let net = build(include_bytes!("../fixtures/station_change.zip")).unwrap();
        let mut q = full_ride();
        q.limits.walk_kmh = 3.6;
        q.policy.pathway_timing = viafold::PathwayTiming::Otp;
        q.policy.transfer_slack_mode = mode;
        q.policy.transfer_slack_s = margin;
        let trip = net.route(&q).unwrap().unwrap();
        assert_eq!(trip.arrival_s, arrival, "{mode:?} {margin}");
        q.arrive_by = true;
        for at in [arrival - 1, arrival, arrival + 1] {
            q.at_s = at;
            assert_eq!(
                net.route(&q).unwrap().map(|r| r.arrival_s),
                (at >= arrival).then_some(arrival),
                "{mode:?} {margin} {at}"
            );
        }
    }
}

#[test]
fn keep_fractional_platform_times_until_the_end_of_each_walk() {
    let graph = build(include_bytes!("../fixtures/station_clock.zip")).unwrap();
    let path = |policy: &str| {
        let q = serde_json::from_value(serde_json::json!({
            "feed": "city", "from": "H:1", "to": "H:2", "pathway_timing": policy
        }))
        .unwrap();
        graph.station_path(&q).unwrap().unwrap()
    };
    assert_eq!(path("per_step").seconds, 240);
    for policy in ["otp", "walk_speed"] {
        let change = path(policy);
        assert_eq!(change.seconds, 239);
        assert_eq!(
            change.steps.iter().map(|s| s.seconds).collect::<Vec<_>>(),
            [120, 119]
        );
    }
}

fn station_at(
    net: &Engine,
    from: &str,
    to: &str,
    kmh: f64,
    timing: viafold::PathwayTiming,
) -> viafold::StationPath {
    let q = serde_json::from_value(serde_json::json!({
        "feed": "city", "from": from, "to": to, "walk_kmh": kmh, "pathway_timing": timing
    }))
    .unwrap();
    net.station_path(&q).unwrap().unwrap()
}

#[test]
fn station_clocks_keep_the_direction_and_do_not_charge_published_times_twice() {
    use viafold::PathwayTiming::{Otp, WalkSpeed};
    let indoor = build(include_bytes!("../fixtures/indoor.zip")).unwrap();
    let timed = build(FEED).unwrap();
    for (kmh, expected_ms) in [(1.8, 8000), (3.6, 4000), (4.5, 3200), (7.2, 2000)] {
        for timing in [WalkSpeed, Otp] {
            for (a, b, stairs) in [("A", "G", 10), ("G", "A", -10)] {
                let step = &station_at(&indoor, a, b, kmh, timing).steps[0];
                assert_eq!(step.stairs, Some(stairs));
                assert_eq!(step.distance_mm, None);
                let descending = timing == Otp && stairs < 0;
                let ms = if descending { 0 } else { expected_ms };
                assert_eq!(step.duration_ms, Some(ms));
                assert_eq!(step.seconds as u64, ms.div_ceil(1000));
                assert_eq!(
                    step.time_source,
                    if descending {
                        "zero_time"
                    } else {
                        "stair_count"
                    }
                );
                assert!(!step.timed);
                let published = &station_at(&timed, a, b, kmh, timing).steps[0];
                assert_eq!(published.seconds, 10);
                assert_eq!(published.duration_ms, Some(10_000));
                assert_eq!(published.time_source, "traversal_time");
                assert!(published.timed);
            }
            let gate = station_at(&indoor, "B", "O", kmh, timing);
            assert_eq!(gate.seconds, u64::from(timing != Otp));
            // An unpriced, unpositioned walkway remains unusable even in
            // the comparison mode.
            let q = serde_json::from_value(serde_json::json!({
                "feed":"city","from":"G","to":"N","pathway_timing":timing
            }))
            .unwrap();
            assert!(indoor.station_path(&q).unwrap().is_none());
        }
    }
}

#[test]
fn station_timing_cannot_weaken_the_profile_and_keeps_lift_wait_separate() {
    use viafold::PathwayTiming::{Otp, WalkSpeed};
    for policy in [
        viafold::AccessProfile::Wheelchair,
        viafold::AccessProfile::StepFree,
    ] {
        let net = with_profile(FEED, policy);
        for (t, seconds, source) in [
            (Otp, 135, "traversal_time_with_wait"),
            (WalkSpeed, 45, "traversal_time"),
        ] {
            let path = station_at(&net, "G", "A", 3.6, t);
            assert_eq!(path.seconds, seconds);
            assert_eq!(path.steps[0].mode, 5);
            assert_eq!(path.steps[0].time_source, source);
            assert!(path.steps[0].timed);
            let mut query = full_ride();
            query.policy.pathway_timing = t;
            let ride = net.route(&query).unwrap().unwrap();
            assert_steps(
                &ride,
                &[
                    ("north", 5),
                    ("lift", seconds),
                    ("transfer", 245),
                    ("exit", 7),
                ],
            );
        }
    }
}

#[test]
fn transfer_and_access_use_the_same_speed_after_reload_and_cache_replacement() {
    use viafold::PathwayTiming::{Otp, PerStep, WalkSpeed};
    let feed = include_bytes!("../fixtures/station_clock.zip");
    let raw = build_from_bytes(STREETS, &[("city.zip", feed)], &BuildOptions::default()).unwrap();
    let saved = raw.to_bytes();
    for net in [Engine::new(raw).unwrap(), build(feed).unwrap()] {
        for timing in [PerStep, WalkSpeed, Otp, PerStep, Otp] {
            let mut q = full_ride();
            q.policy.pathway_timing = timing;
            let mut access =
                viafold::StopAccessRequest::new(viafold::Coordinate::new(-77.05, 38.9));
            access.pathway_timing = timing;
            let reached = net.stop_access(&access).unwrap();
            let a = reached.stops.iter().find(|s| s.id == "A").unwrap();
            let individual = timing == PerStep;
            assert_eq!(a.seconds, if individual { 37 } else { 18 });
            let step = &station_at(&net, "G", "A", 3.6, timing).steps[0];
            assert_eq!(
                step.time_source,
                if individual {
                    "stair_count"
                } else {
                    "coordinates"
                }
            );
            assert_eq!(step.duration_ms, (!individual).then_some(11119));
            assert_eq!(step.stairs, Some(-31));
            let arrival = if individual { 31208 } else { 30608 };
            for turns in [false, true] {
                q.policy.walk_intersections = turns;
                q.arrive_by = false;
                q.at_s = 28500;
                let ride = net.route(&q).unwrap().unwrap();
                assert_eq!(ride.arrival_s, arrival);
                let viafold::Leg::Walk(change) = &ride.journey.legs[2] else {
                    panic!("missing walk")
                };
                assert_eq!(
                    change.station_steps[0].duration_ms,
                    (!individual).then_some(119400)
                );
                assert_eq!(
                    change.station_steps[1].duration_ms,
                    (!individual).then_some(119600)
                );
                assert_eq!(
                    change.station_steps[1].seconds,
                    if individual { 120 } else { 119 }
                );
                q.arrive_by = true;
                q.at_s = arrival - 1;
                assert!(net.route(&q).unwrap().is_none());
                q.at_s = arrival;
                let latest = net.route(&q).unwrap().unwrap().departure_s;
                q.arrive_by = false;
                for (offset, meets) in [(-1, true), (0, true), (1, false)] {
                    q.at_s = latest.checked_add_signed(offset).unwrap();
                    assert_eq!(
                        net.route(&q)
                            .unwrap()
                            .is_some_and(|r| r.arrival_s <= arrival),
                        meets
                    );
                }
            }
        }
        assert_eq!(net.network().to_bytes(), saved);
    }
}

#[test]
fn keep_submillimetre_source_lengths_and_lift_levels_separate_from_distance() {
    use viafold::PathwayTiming::{Otp, WalkSpeed};
    let net = build(include_bytes!("../fixtures/station_levels.zip")).unwrap();
    assert_eq!(net.info().graph_format, 8);
    for timing in [Otp, WalkSpeed] {
        let east = station_at(&net, "E", "H:1", 3.6, timing);
        assert_eq!(east.distance_mm, Some(37186));
        assert_eq!(east.steps[0].duration_ms, Some(37185));
        assert_eq!(east.seconds, 38);
    }
    for (from, to) in [("H:1", "H:2"), ("H:2", "H:1")] {
        let lift = station_at(&net, from, to, 3.6, Otp);
        assert_eq!(lift.steps[0].time_source, "lift_levels");
        assert_eq!(lift.steps[0].duration_ms, Some(140_000));
        assert!(!lift.steps[0].timed);
        assert_eq!(lift.seconds, 90 + 50);
    }
    let missing = serde_json::from_value(serde_json::json!({
        "feed":"city","from":"G","to":"A","step_free":true,"pathway_timing":"otp"
    }))
    .unwrap();
    let fallback = net.station_path(&missing).unwrap().unwrap();
    assert_eq!(fallback.steps[0].time_source, "lift_estimate");
    assert_eq!(fallback.seconds, 110);
    let invalid = include_bytes!("../fixtures/station_duplicate_level.zip");
    assert!(build(invalid).is_err());
    assert!(viafold::validate_gtfs(invalid).unwrap().high > 0);
}

#[test]
fn parent_anchors_can_supply_a_comparison_time_but_never_measured_distance() {
    use viafold::PathwayTiming::{Otp, WalkSpeed};
    let graph = build(include_bytes!("../fixtures/station_levels.zip")).unwrap();
    let safer = station_at(&graph, "G", "A", 3.6, WalkSpeed);
    assert_eq!(safer.seconds, 4);
    let alternative = station_at(&graph, "G", "A", 3.6, Otp);
    assert_eq!(alternative.seconds, 12);
    let step = &alternative.steps[0];
    assert_eq!(step.time_source, "parent_coordinates");
    assert_eq!(step.duration_ms, Some(11119));
    assert_eq!(step.distance_mm, None);
    assert_eq!(alternative.distance_mm, None);
    assert!(!step.positioned && !step.measured && !step.timed);
    let query = serde_json::from_value(serde_json::json!({
        "feed":"city","from":"G","to":"A","pathway_timing":"otp","max_distance_mm":12000
    }))
    .unwrap();
    let known = graph.station_path(&query).unwrap().unwrap();
    assert_eq!(known.steps[0].mode, 5);
    assert_eq!(known.steps[0].time_source, "lift_estimate");
}

#[test]
fn station_clocks_do_not_reprice_unrelated_streets_or_bypass_mode_validation() {
    let net = build(include_bytes!("../fixtures/fixture.zip")).unwrap();
    let mut q = full_ride();
    let expected = serde_json::to_value(net.route(&q).unwrap()).unwrap();
    for timing in [
        viafold::PathwayTiming::WalkSpeed,
        viafold::PathwayTiming::Otp,
    ] {
        q.policy.pathway_timing = timing;
        assert_eq!(
            serde_json::to_value(net.route(&q).unwrap()).unwrap(),
            expected
        );
        for mode in [viafold::TravelMode::Bike, viafold::TravelMode::Drive] {
            let mut other = q.clone();
            other.mode = mode;
            assert!(net.route(&other).unwrap_err().contains("pathway_timing"));
        }
    }
    assert!(
        serde_json::from_str::<viafold::RoutePolicy>(r#"{"pathway_timing":"nearest"}"#).is_err()
    );
}

#[test]
fn concurrent_passengers_share_one_graph_without_sharing_clock_assumptions() {
    use viafold::PathwayTiming::{Otp, PerStep, WalkSpeed};
    let net = build(include_bytes!("../fixtures/station_clock.zip")).unwrap();
    let cases = [
        (PerStep, 3.6, Some(31208)),
        (Otp, 3.6, Some(30608)),
        (WalkSpeed, 1.8, None),
        (WalkSpeed, 7.2, Some(30608)),
    ];
    let barrier = std::sync::Barrier::new(cases.len());
    std::thread::scope(|scope| {
        let (barrier, net) = (&barrier, &net);
        for (timing, speed, arrival) in cases {
            scope.spawn(move || {
                let mut q = full_ride();
                q.policy.pathway_timing = timing;
                q.limits.walk_kmh = speed;
                q.limits.threads = 1;
                barrier.wait();
                for _ in 0..8 {
                    assert_eq!(net.route(&q).unwrap().map(|r| r.arrival_s), arrival);
                }
            });
        }
    });
}
