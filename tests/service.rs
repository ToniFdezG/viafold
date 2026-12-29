//! Independent multi-operator, service-day, and GTFS transfer regressions.
#[path = "service/alternatives.rs"]
mod alternatives;
#[path = "service/itineraries.rs"]
mod itineraries;
#[path = "service/sampling.rs"]
mod sampling;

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

fn crossing() -> Engine {
    loaded(&build(&[("line.zip", include_bytes!("fixtures/cross_calendar.zip"))]).unwrap())
}

fn night_request(date: u32) -> RouteRequest {
    let mut q = query();
    q.date = date;
    q.at_s = 23 * 3600 + 50 * 60;
    q.limits.extended_hours = true;
    q
}

#[test]
fn a_transfer_spanning_two_service_dates_preserves_each_vehicle_identity() {
    let net = crossing();
    for (date, first, second) in [
        (20260717, "2026-07-17", "2026-07-18"),
        (20261231, "2026-12-31", "2027-01-01"),
    ] {
        let mut q = night_request(date);
        assert!(net.route(&q).unwrap().is_none());
        q.limits.adjacent_days = true;
        let trip = net.route(&q).unwrap().unwrap();
        assert_eq!(trip.arrival_s, 87601);
        assert_eq!(trip.journey.clock_date, first);
        assert_eq!(trip.journey.arrival_time, "24:20:01");
        let dates: Vec<_> = trip
            .journey
            .legs
            .iter()
            .filter_map(|l| match l {
                Leg::Transit(t) => t.service_date.as_deref(),
                _ => None,
            })
            .collect();
        assert_eq!(dates, [first, second]);
        q.arrive_by = true;
        q.at_s = trip.arrival_s;
        let latest = net.route(&q).unwrap().unwrap();
        assert_eq!(latest.departure_s, 86400 + 120 - 62);
        assert_eq!(identities(&latest), [("line", "A:2"), ("line", "B:1")]);
        q.arrive_by = false;
        q.at_s = latest.departure_s;
        assert_eq!(net.route(&q).unwrap().unwrap().arrival_s, latest.arrival_s);
        q.at_s += 1;
        assert!(
            net.route(&q)
                .unwrap()
                .is_none_or(|c| c.arrival_s > latest.arrival_s)
        );
    }
}

fn days(r: &viafold::Candidate) -> Vec<(&str, i32)> {
    r.journey
        .legs
        .iter()
        .filter_map(|l| match l {
            Leg::Transit(t) => Some((
                t.service_date.as_deref().unwrap(),
                t.service_offset_s.unwrap_or_default(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn previous_day_carries_service_even_with_no_anchor_calendar() {
    let net = crossing();
    let mut q = query();
    q.date = 20260722;
    q.at_s = 0;
    q.destination = viafold::Coordinate::new(-77.04, 38.905);
    assert!(net.route(&q).is_err());
    q.limits.adjacent_days = true;
    let trip = net.route(&q).unwrap().unwrap();
    assert_eq!(trip.arrival_s, 361);
    assert_eq!(trip.journey.clock_date, "2026-07-22");
    assert_eq!(days(&trip), [("2026-07-21", -86400)]);
    assert_eq!(identities(&trip), [("line", "A:2")]);
    q.date = 20260718;
    q.destination = viafold::Coordinate::new(-77.03, 38.91);
    let joined = net.route(&q).unwrap().unwrap();
    assert_eq!(joined.arrival_s, 1201);
    assert_eq!(days(&joined), [("2026-07-17", -86400), ("2026-07-18", 0)]);
    q.limits.adjacent_days = false;
    assert!(net.route(&q).unwrap().is_none());
    q.limits.adjacent_days = true;
    q.mode = viafold::TravelMode::Walk;
    assert!(net.route(&q).is_err());
}

#[test]
fn spring_and_fall_shift_the_calendar_not_the_duration_of_any_vehicle() {
    let net = crossing();
    let mut q = night_request(20260307);
    q.limits.adjacent_days = true;
    q.limits.extended_hours = false;
    let spring = net.route(&q).unwrap().unwrap();
    assert_eq!(spring.arrival_s, 87601);
    assert_eq!(identities(&spring)[1].1, "B:2");
    assert_eq!(days(&spring)[1], ("2026-03-08", 23 * 3600));
    q.date = 20261031;
    assert!(net.route(&q).unwrap().is_none());
    q.limits.trip_minutes = 100;
    let autumn = net.route(&q).unwrap().unwrap();
    assert_eq!(autumn.arrival_s, 91201);
    assert_eq!(identities(&autumn)[1].1, "B:1");
    assert_eq!(days(&autumn)[1], ("2026-11-01", 25 * 3600));
}

#[test]
fn concurrent_dates_keep_clock_changes_and_arrival_deadlines_separate() {
    let net = crossing();
    let base = net.network().to_bytes();
    let barrier = std::sync::Barrier::new(8);
    let dates = [
        (20260307, "2026-03-08", 23, 87601),
        (20260717, "2026-07-18", 24, 87601),
        (20261031, "2026-11-01", 25, 91201),
        (20261231, "2027-01-01", 24, 87601),
    ];
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let (net, barrier) = (&net, &barrier);
            scope.spawn(move || {
                barrier.wait();
                for round in 0..12 {
                    let (date, next, hours, arrival) = dates[(round + worker) % dates.len()];
                    let mut request = night_request(date);
                    request.limits.adjacent_days = true;
                    request.limits.trip_minutes = 100;
                    if worker >= dates.len() {
                        request.arrive_by = true;
                        request.at_s = arrival;
                    }
                    let trip = net.route(&request).unwrap().unwrap();
                    assert_eq!(trip.arrival_s, arrival);
                    assert_eq!(days(&trip)[1], (next, hours * 3600));
                }
            });
        }
    });
    assert_eq!(net.network().to_bytes(), base);
}

fn window_matrix(date: u32, at_s: u32) -> viafold::MatrixRequest {
    serde_json::from_value(serde_json::json!({
        "date":date,"departures_s":[at_s],
        "origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"adjacent_days":true}
    }))
    .unwrap()
}

fn run_matrix(net: &Engine, q: &viafold::MatrixRequest) -> Vec<Option<u32>> {
    let mut times = Vec::new();
    net.matrix(q, |r| {
        times.extend_from_slice(r.minutes);
        Ok(())
    })
    .unwrap();
    times
}

#[test]
fn matrices_and_accessibility_use_the_same_two_calendars_as_the_deadline() {
    let net = crossing();
    let mut start = window_matrix(20260717, 85800);
    start.departures_s = vec![85800, 86400, 86460];
    assert_eq!(run_matrix(&net, &start), [Some(30), Some(20), None]);
    assert_eq!(run_matrix(&net, &window_matrix(20260718, 0)), [Some(20)]);
    let scores = viafold::AccessibilityRequest {
        query: start,
        opportunities: vec![vec![2.]],
        cutoffs: vec![25, 35],
        decay: Default::default(),
    };
    let mut values = Vec::new();
    net.accessibility(&scores, |r| {
        values.push(r.values.unwrap().to_vec());
        Ok(())
    })
    .unwrap();
    assert_eq!(values, [[0., 2.], [2., 2.], [0., 0.]]);
    // The following date is no longer active after the day-specific cancellation.
    let cancelled = viafold::kernel::TripUpdate {
        trip: "B:1".into(),
        cancelled: true,
        ..Default::default()
    };
    let revised = Engine::new(
        viafold::kernel::apply_trip_updates(net.network(), "line", 20260718, &[cancelled]).unwrap(),
    )
    .unwrap();
    assert_eq!(run_matrix(&revised, &scores.query), [None, None, None]);
    let mut q = night_request(20260717);
    q.limits.adjacent_days = true;
    assert!(revised.route(&q).unwrap().is_none());
    assert_eq!(net.route(&q).unwrap().unwrap().arrival_s, 87601);
}

#[test]
fn adjacent_dates_match_an_independently_rolled_gtfs_for_search_sampling_and_contours() {
    for (multi, flat) in [
        (
            include_bytes!("fixtures/cross_calendar.zip").as_slice(),
            include_bytes!("fixtures/rolled_calendar.zip").as_slice(),
        ),
        (
            include_bytes!("fixtures/cross_frequency.zip"),
            include_bytes!("fixtures/rolled_frequency.zip"),
        ),
    ] {
        let projected = build(&[("line.zip", multi)]).unwrap();
        let static_net = build(&[("line.zip", flat)]).unwrap();
        let mut q = night_request(20260717);
        q.allow_estimates = true;
        for at in [
            85800, 86037, 86038, 86039, 86400, 86457, 86458, 86459, 87000, 87599, 87600, 87601,
            87602, 88201,
        ] {
            for deadline in [false, true] {
                q.at_s = at;
                q.arrive_by = deadline;
                let clocks = |c: viafold::Candidate| (c.departure_s, c.arrival_s, c.estimated);
                q.limits.adjacent_days = false;
                let wanted = static_net.route(&q).unwrap().map(clocks);
                q.limits.adjacent_days = true;
                assert_eq!(
                    projected.route(&q).unwrap().map(clocks),
                    wanted,
                    "{at} {deadline}"
                );
            }
        }
        let mut m = window_matrix(20260717, 85800);
        m.departures_s = vec![85500, 85800, 86038, 86399, 86400, 86460];
        m.origins.push(viafold::Coordinate::new(-77.04, 38.905));
        m.destinations
            .push(viafold::Coordinate::new(-77.04, 38.905));
        m.limits.extended_hours = true;
        m.sampling.window_minutes = 10;
        m.sampling.draws_per_minute = 3;
        m.sampling.percentiles = vec![5, 50, 95];
        for seed in [11, 2718] {
            m.limits.seed = seed;
            m.limits.adjacent_days = false;
            m.limits.threads = 1;
            let times = run_matrix(&static_net, &m);
            assert!(times.iter().any(Option::is_some));
            m.limits.adjacent_days = true;
            m.limits.threads = 2;
            assert_eq!(run_matrix(&projected, &m), times);
        }
        let mut reach: viafold::ReachRequest = serde_json::from_value(serde_json::json!({
          "origin":[-77.05,38.9],"date":20260717,"at_s":85800,
          "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"extended_hours":true},
          "cutoffs":[5,20,40],"zoom":12
        }))
        .unwrap();
        let expected = serde_json::to_value(static_net.reach(&reach).unwrap()).unwrap();
        reach.limits.adjacent_days = true;
        assert_eq!(
            serde_json::to_value(projected.reach(&reach).unwrap()).unwrap(),
            expected
        );
    }
}

#[test]
fn frequency_start_anchors_departure_without_charging_the_initial_dwell_twice() {
    let source = build(&[("line.zip", include_bytes!("fixtures/frequency_dwell.zip"))]).unwrap();
    let no_dwell = build(&[("line.zip", include_bytes!("fixtures/exact_frequency.zip"))]).unwrap();
    let mut q = query();
    q.destination = viafold::Coordinate::new(-77.04, 38.905);
    for net in [&source, &loaded(&source)] {
        for (start, expected) in [
            (28737, Some(29401)),
            (28738, Some(29401)),
            (28739, Some(29701)),
            (29038, Some(29701)),
            (29039, None),
        ] {
            q.at_s = start;
            q.arrive_by = false;
            let arrival = net.route(&q).unwrap().map(|c| c.arrival_s);
            assert_eq!(arrival, expected, "departure {start}");
        }
        for (end, expected) in [
            (29400, None),
            (29401, Some(28738)),
            (29402, Some(28738)),
            (29701, Some(29038)),
        ] {
            q.at_s = end;
            q.arrive_by = true;
            let departure = net.route(&q).unwrap().map(|c| c.departure_s);
            assert_eq!(departure, expected, "deadline {end}");
        }
        let t = net
            .timetable(&viafold::TimetableRequest {
                date: 20260715,
                feed: "line".into(),
                trip: "A:1".into(),
                interpolation: Default::default(),
            })
            .unwrap()
            .unwrap();
        assert_eq!((t.periods[0].start_s, t.periods[0].end_s), (28800, 29400));
        assert_eq!(
            (
                t.calls[0].arrival_s,
                t.calls[0].departure_s,
                t.calls[1].arrival_s
            ),
            (-120, 0, 600)
        );
        assert_eq!(dwell_matrix(net), dwell_matrix(&no_dwell));
        q.limits.adjacent_days = true;
        q.arrive_by = true;
        q.at_s = 29401;
        assert_eq!(net.route(&q).unwrap().unwrap().departure_s, 28738);
        q.limits.adjacent_days = false;
    }
}

fn dwell_matrix(net: &Engine) -> Vec<Option<u32>> {
    let q = serde_json::from_value(serde_json::json!({
        "origins":[[-77.05,38.9]],"destinations":[[-77.04,38.905]],
        "date":20260715,"departures_s":[28500,28738,28739,29038,29039],
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":1}
    }))
    .unwrap();
    let mut result = Vec::new();
    net.matrix(&q, |r| {
        result.extend_from_slice(r.minutes);
        Ok(())
    })
    .unwrap();
    assert!(result.iter().any(Option::is_some));
    result
}

#[test]
fn expected_headways_keep_the_same_anchor_and_never_become_published() {
    let net = build(&[("line.zip", include_bytes!("fixtures/headway_dwell.zip"))]).unwrap();
    let mut q = query();
    q.destination = viafold::Coordinate::new(-77.04, 38.905);
    assert!(net.route(&q).unwrap_err().contains("estimated"));
    q.allow_estimates = true;
    let c = net.route(&q).unwrap().unwrap();
    assert!(c.estimated);
    assert_eq!(c.arrival_s, 28800 + 150 + 600 + 1);
}

#[test]
fn transfer_slack_can_follow_the_published_minimum_on_an_inclusive_boundary() {
    // At H:1 the trip pair A:1 to B:1 overrides a station prohibition.
    // The incoming train arrives at 08:10. The outgoing one leaves at
    // 08:15. A 300 s minimum consumes the entire interchange interval.
    for (bytes, next) in [
        (
            include_bytes!("fixtures/specific_change.zip").as_slice(),
            None,
        ),
        (
            include_bytes!("fixtures/different_platforms.zip").as_slice(),
            Some(31201),
        ),
    ] {
        let engine = build(&[("links.zip", bytes)]).unwrap();
        for graph in [&engine, &loaded(&engine)] {
            let arrival = |q: &RouteRequest| graph.route(q).unwrap().map(|c| c.arrival_s);
            let mut q = query();
            q.policy.transfer_slack_s = 1;
            assert_eq!(arrival(&q), Some(30601));
            q.policy = serde_json::from_str(
                r#"{"transfer_slack_mode":"after_minimum","transfer_slack_s":0}"#,
            )
            .unwrap();
            assert_eq!(arrival(&q), Some(30601));
            q.policy.transfer_slack_s = 1;
            assert_eq!(arrival(&q), next);
            q.arrive_by = true;
            q.at_s = 30601;
            assert_eq!(arrival(&q), None);
            q.policy.transfer_slack_s = 0;
            let latest = graph.route(&q).unwrap().unwrap();
            assert_eq!(latest.arrival_s, 30601);
            q.arrive_by = false;
            q.at_s = latest.departure_s;
            assert_eq!(arrival(&q), Some(30601));
            q.at_s += 1;
            assert_eq!(arrival(&q), next);
        }
    }
}

#[test]
fn transfer_margin_cannot_override_a_ban_or_shorten_a_physical_walk() {
    for feed in [
        include_bytes!("fixtures/station_closed.zip").as_slice(),
        include_bytes!("fixtures/different_platforms.zip"),
    ] {
        let engine = build(&[("sample.zip", feed)]).unwrap();
        let mut q = query();
        q.policy =
            serde_json::from_str(r#"{"transfer_slack_mode":"after_minimum","transfer_slack_s":0}"#)
                .unwrap();
        q.limits.walk_minutes = 1;
        assert!(engine.route(&q).unwrap().is_none());
    }
    assert!(
        serde_json::from_str::<viafold::RoutePolicy>(r#"{"transfer_slack_mode":"add_walk_twice"}"#)
            .is_err()
    );
}
