//! Independent multi-operator, service-day, and GTFS transfer regressions.
use viafold::kernel::{BuildOptions, Network, build_from_bytes};
use viafold::{Engine, Leg, RouteRequest};

const GRID: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const WEEK: &[u8] = include_bytes!("fixtures/weekday.zip");
const SUN: &[u8] = include_bytes!("fixtures/sunday.zip");
fn build(files: &[(&str, &[u8])]) -> Result<Engine, String> {
    Engine::new(build_from_bytes(GRID, files, &BuildOptions::default()).map_err(|e| e.to_string())?)
}
fn loaded(layer: &Engine) -> Engine {
    Engine::new(Network::from_bytes(&layer.network().to_bytes()).unwrap()).unwrap()
}
fn query() -> RouteRequest {
    serde_json::from_str(
        r#"{
        "origin":[-77.05,38.9],"destination":[-77.03,38.91],
        "at_s":28500,"date":20260715,
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}
    }"#,
    )
    .unwrap()
}

fn identities(c: &viafold::Candidate) -> Vec<(&str, &str)> {
    c.journey
        .legs
        .iter()
        .filter_map(|l| {
            let Leg::Transit(t) = l else {
                return None;
            };
            let id = t.trip.as_ref().unwrap();
            Some((id.feed.as_deref().unwrap(), id.id.as_str()))
        })
        .collect()
}

#[test]
fn separate_namespaces_dates_unicode_and_reload() {
    let graph = build(&[("local.zip", WEEK), ("regional.zip", SUN)]).unwrap();
    let mut q = query();
    for net in [&graph, &loaded(&graph)] {
        for (day, hour, feed) in [
            (20260715, 8, "local"),
            (20260718, 8, "local"),
            (20260719, 9, "regional"),
        ] {
            q.date = day;
            q.at_s = hour * 3600 - 300;
            let c = net.route(&q).unwrap().unwrap();
            assert_eq!(identities(&c), [(feed, "A:1"), (feed, "B:1")]);
            let Leg::Transit(t) = &c.journey.legs[1] else {
                panic!()
            };
            assert_eq!(t.to.stop.as_ref().unwrap().id, "H:1");
            assert_eq!(t.to.name.as_deref(), Some("駅"));
            assert_eq!(t.from.name.as_deref(), Some("Αγορά"));
            assert_eq!(t.route.id.as_ref().unwrap().id, "L:1");
            assert_eq!(c.arrival_s, hour * 3600 + 1801);
        }
        q.date = 20260716;
        assert!(net.route(&q).unwrap_err().contains("no active"));
    }
}
#[test]
fn incompatible_agency_clocks_and_missing_minimum_must_not_pass_silently() {
    assert!(
        build(&[
            ("a.zip", WEEK),
            ("b.zip", include_bytes!("fixtures/mixed_clock.zip"))
        ])
        .is_err()
    );
    assert!(build(&[("missing.zip", include_bytes!("fixtures/bad_change.zip"))]).is_err());
}

#[test]
fn minimum_from_alighting_and_prohibition_apply_to_changes_but_not_egress() {
    let net = build(&[("min.zip", include_bytes!("fixtures/station_minimum.zip"))]).unwrap();
    let mut q = query();
    for graph in [&net, &loaded(&net)] {
        let c = graph.route(&q).unwrap().unwrap();
        assert_eq!(c.arrival_s, 31201);
        assert_eq!(identities(&c)[1], ("min", "B:2"));
        let mut end = query();
        end.arrive_by = true;
        end.at_s = 30601;
        assert!(graph.route(&end).unwrap().is_none());
    }
    let closed = build(&[("closure.zip", include_bytes!("fixtures/station_closed.zip"))]).unwrap();
    assert!(closed.route(&q).unwrap().is_none());
    q.destination = viafold::Coordinate::new(-77.04, 38.905);
    assert_eq!(closed.route(&q).unwrap().unwrap().arrival_s, 29401);
}

#[test]
fn trip_rules_preserve_a_later_feasible_inbound_and_the_most_specific_rule() {
    for (input, first) in [
        (
            include_bytes!("fixtures/later_inbound.zip").as_slice(),
            "A:2",
        ),
        (
            include_bytes!("fixtures/specific_change.zip").as_slice(),
            "A:1",
        ),
    ] {
        let graph = build(&[("test.zip", input)]).unwrap();
        for net in [&graph, &loaded(&graph)] {
            let mut q = query();
            let c = net.route(&q).unwrap().unwrap();
            assert_eq!(c.arrival_s, 30601);
            assert_eq!(identities(&c), [("test", first), ("test", "B:1")]);
            q.at_s = 30601;
            q.arrive_by = true;
            let reverse = net.route(&q).unwrap().unwrap();
            assert_eq!(identities(&reverse), identities(&c));
            q.arrive_by = false;
            q.at_s = reverse.departure_s + 1;
            assert!(net.route(&q).unwrap().is_none_or(|a| a.arrival_s > 30601));
        }
    }
}

#[test]
fn minimum_counts_walking_and_is_directed() {
    let graph = build(&[(
        "lines.zip",
        include_bytes!("fixtures/different_platforms.zip"),
    )])
    .unwrap();
    let mut q = query();
    q.policy.transfer_slack_s = 0;
    let c = graph.route(&q).unwrap().unwrap();
    assert_eq!(c.arrival_s, 30601);
    assert_eq!(identities(&c)[0].1, "A:1");
    assert_eq!(c.journey.legs.len(), 5);
    q.at_s = 28800;
    let late = graph.route(&q).unwrap().unwrap();
    assert_eq!(late.arrival_s, 31201);
}
#[test]
fn exact_headway_departures_remain_scheduled_and_stop_at_the_exclusive_end() {
    let net = build(&[(
        "on-time.zip",
        include_bytes!("fixtures/exact_frequency.zip"),
    )])
    .unwrap();
    let mut q = query();
    q.destination = viafold::Coordinate::new(-77.04, 38.905);
    q.at_s = 28800;
    let c = net.route(&q).unwrap().unwrap();
    assert!(!c.estimated);
    assert_eq!(c.arrival_s, 29701);
    q.at_s = 29100;
    assert!(net.route(&q).unwrap().is_none());
}

#[test]
fn graph_carries_its_clock_and_rule_count_but_no_local_feed_directory() {
    let graph = build(&[(
        "local/private/lines.zip",
        include_bytes!("fixtures/station_minimum.zip"),
    )])
    .unwrap();
    let bytes = graph.network().to_bytes();
    assert!(!bytes.windows(13).any(|w| w == b"local/private"));
    let copy = loaded(&graph);
    assert_eq!(copy.info().agency_timezone, Some("America/New_York"));
    assert_eq!(copy.info().transfer_rules, 1);
    assert_eq!(copy.info().unsupported_trip_links, 0);
    assert_eq!(copy.network().to_bytes(), bytes);
    assert!(copy.warnings().iter().any(|w| w.contains("transfers.txt")));
    assert!(build(&[("a.zip", WEEK), ("a.zip", SUN)]).is_err());
}

#[test]
fn overnight_deadline_and_samples_use_the_original_service_date() {
    let net = loaded(&build(&[("night.zip", include_bytes!("fixtures/night.zip"))]).unwrap());
    let mut q = query();
    q.date = 20260717; // Friday. No Saturday service.
    q.at_s = 86100; // 23:55
    assert!(net.route(&q).is_err());
    let make = |enabled| {
        serde_json::from_value::<viafold::MatrixRequest>(serde_json::json!({
            "date":20260717,"departures_s":[86100,86400],
            "origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],
            "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"extended_hours":enabled}
        }))
    };
    let mut rows = Vec::new();
    let mut accept = |r: viafold::MatrixRow<'_>| {
        rows.push(r.minutes[0]);
        Ok(())
    };
    assert!(net.matrix(&make(false).unwrap(), &mut accept).is_err());
    net.matrix(&make(true).unwrap(), &mut accept).unwrap();
    assert_eq!(rows, [Some(35), None]);
    q.limits = make(true).unwrap().limits;
    let trip = net.route(&q).unwrap().unwrap();
    assert_eq!(trip.arrival_s, 88201);
    assert_eq!(trip.journey.clock_date, "2026-07-17");
    assert_eq!(trip.journey.arrival_time, "24:30:01");
    assert!(!trip.estimated);
    q.at_s = trip.arrival_s;
    q.arrive_by = true;
    let latest = net.route(&q).unwrap().unwrap();
    assert_eq!(latest.departure_s, 86338);
    q.at_s -= 1;
    assert!(net.route(&q).unwrap().is_none());
    q.at_s = latest.departure_s + 1;
    q.arrive_by = false;
    assert!(net.route(&q).unwrap().is_none());
    q.at_s = 86100;
    let via = viafold::ViaRequest {
        query: q.clone(),
        visits: vec![viafold::Visit {
            point: viafold::Coordinate::new(-77.04, 38.905),
            stay_s: 120,
            start_from_s: 87010,
            start_by_s: Some(87020),
        }],
        endpoint_walk_s: None,
    };
    let chain = net.via(&via).unwrap().unwrap();
    assert_eq!(chain.arrival_s, 88201);
    assert_eq!(chain.visits[0].start_s, 87010);
    q.date = 20260718;
    assert!(net.route(&q).is_err());
    q.date = 20260717;
    q.at_s = 48 * 3600;
    assert!(net.route(&q).is_err());
}

#[test]
fn original_stop_sequences_resolve_repeated_stops_after_reload() {
    let source = build(&[
        ("local.zip", include_bytes!("fixtures/loop.zip")),
        ("other.zip", WEEK),
    ])
    .unwrap();
    let restored = loaded(&source);
    for engine in [&source, &restored] {
        for (feed, trip, expected) in [
            (
                "local",
                "loop",
                vec![("A", 0), ("H:1", 15), ("A", 42), ("B", 100)],
            ),
            ("other", "A:1", vec![("A", 1), ("H:1", 2)]),
        ] {
            let req = viafold::TimetableRequest {
                date: 20260715,
                feed: feed.into(),
                trip: trip.into(),
                interpolation: Default::default(),
            };
            let schedule = serde_json::to_value(engine.timetable(&req).unwrap().unwrap()).unwrap();
            let calls = schedule["calls"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| {
                    (
                        c["stop"].as_str().unwrap(),
                        c["stop_sequence"].as_i64().unwrap_or(-1),
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(calls, expected);
        }
    }
}
