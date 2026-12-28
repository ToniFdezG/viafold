//! Inventory and discovery must preserve the identity of each feed.
use serde_json::{Value, json};
use viafold::kernel::{self as k, CallChange, CallUpdate, TripUpdate};
use viafold::{
    CancelToken, Coordinate, Engine, Near, RoutesRequest, StopsRequest, TimetableRequest,
};

const DAY: u32 = 20260715;
const BASIC: &[u8] = include_bytes!("fixtures/fixture.zip");
const INDOOR: &[u8] = include_bytes!("fixtures/indoor.zip");
const LOOP: &[u8] = include_bytes!("fixtures/loop.zip");

fn build(feeds: &[(&str, &[u8])]) -> Engine {
    let base = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        feeds,
        &Default::default(),
    )
    .unwrap();
    Engine::new(k::Network::from_bytes(&base.to_bytes()).unwrap()).unwrap()
}
fn line(bytes: &[u8]) -> Engine {
    build(&[("line.zip", bytes)])
}
fn stops(q: Value) -> StopsRequest {
    serde_json::from_value(q).unwrap()
}
fn routes(q: Value) -> RoutesRequest {
    serde_json::from_value(q).unwrap()
}
fn locations(net: &Engine, q: Value) -> Vec<&str> {
    net.stops(&stops(q))
        .unwrap()
        .stops
        .into_iter()
        .map(|s| s.id)
        .collect()
}
fn lines(net: &Engine, q: Value) -> Vec<&str> {
    net.routes(&routes(q))
        .unwrap()
        .routes
        .into_iter()
        .map(|r| r.id)
        .collect()
}

#[test]
fn scoped_lines_include_metadata_and_one_dated_timetable_witness() {
    let net = build(&[("z.zip", BASIC), ("a.zip", BASIC)]);
    let result = net
        .routes(&routes(json!({"text":" FiRST roUTE ", "date":DAY})))
        .unwrap();
    assert_eq!(
        result
            .routes
            .iter()
            .map(|r| (r.feed, r.id))
            .collect::<Vec<_>>(),
        [("a", "R1"), ("z", "R1")]
    );
    for r in result.routes {
        assert_eq!(
            (r.agency_id, r.agency_name),
            (Some("fixture"), Some("Fixture Transit"))
        );
        assert_eq!(
            (r.short_name, r.long_name),
            (Some("R1"), Some("First Route"))
        );
        assert_eq!(
            (
                r.route_type,
                r.mode,
                r.patterns,
                r.scheduled_trips,
                r.frequency_templates
            ),
            (3, Some("BUS"), 1, 1, 0)
        );
        let q: TimetableRequest =
            serde_json::from_value(json!({"feed":r.feed,"trip":r.example_trip,"date":DAY}))
                .unwrap();
        assert_eq!(net.timetable(&q).unwrap().unwrap().route, r.id);
    }
    let near = net
        .stops(&stops(
            json!({"feed":"z","id":"X","route":"R1","date":DAY,"text":"nsf"}),
        ))
        .unwrap();
    assert_eq!(near.stops.len(), 1);
    let s = &near.stops[0];
    assert_eq!((s.feed, s.id, s.name), ("z", "X", Some("Transfer")));
    assert!(s.linked && !s.mapped_station);
    assert_eq!(s.distance_m, None);
    assert_eq!(
        lines(&net, json!({"feed":"z","stop":"X","mode":"BUS"})),
        ["R1", "R2"]
    );
    assert!(lines(&net, json!({"feed":"z","stop":"A","id":"R2"})).is_empty());
    assert!(locations(&net, json!({"feed":"missing","id":"A"})).is_empty());
    assert!(lines(&net, json!({"feed":"z","stop":"missing"})).is_empty());
}

#[test]
fn station_locations_keep_missing_positions_and_service_exceptions() {
    let net = line(INDOOR);
    assert_eq!(locations(&net, json!({})).len(), 12);
    let result = net.stops(&stops(json!({"text":"CONCOURSE"}))).unwrap();
    let g = &result.stops[0];
    assert_eq!((g.id, g.point, g.distance_m), ("G", None, None));
    assert!(g.mapped_station);
    let here = json!({"near":{"point":[-77.05,38.9],"radius_m":0}});
    assert_eq!(locations(&net, here.clone()), ["A", "N", "S"]);
    assert!(
        net.stops(&stops(here))
            .unwrap()
            .stops
            .iter()
            .all(|s| s.distance_m == Some(0.0))
    );
    let bbox = json!({"bbox":[-77.05,38.9,-77.05,38.9],"date":DAY});
    let result = net.stops(&stops(bbox)).unwrap();
    assert_eq!(result.stops.len(), 1);
    assert_eq!(result.stops[0].wheelchair_boarding, Some(true));
    assert_eq!(
        locations(&net, json!({"feed":"line","route":"L:1","date":DAY})),
        ["A", "H:1"]
    );
    assert_eq!(lines(&net, json!({"date":DAY,"mode":"RAIL"})), ["L:2"]);
    assert!(locations(&net, json!({"date":20260716})).is_empty());
    assert!(lines(&net, json!({"date":20260716})).is_empty());
    assert_eq!(
        locations(&net, json!({"date":20260718})),
        ["A", "B", "H:1", "H:2"]
    );
    assert_eq!(lines(&net, json!({"date":20260718})), ["L:1", "L:2"]);
}

#[test]
fn repeated_stops_keep_one_pattern_and_skip_pass_throughs() {
    let net = line(LOOP);
    for (needle, id) in [
        ("ΑΓΟΡΆ", "A"),
        ("H:1", "H:1"),
        ("駅", "H:1"),
        ("MUSÉE", "B"),
    ] {
        assert_eq!(locations(&net, json!({"text":needle})), [id]);
    }
    let at_a = net
        .routes(&routes(json!({"feed":"line","stop":"A","date":DAY})))
        .unwrap();
    let r = &at_a.routes[0];
    assert_eq!((r.id, r.patterns, r.scheduled_trips), ("L:1", 1, 1));
    assert_eq!(
        locations(&net, json!({"feed":"line","route":"L:1"})),
        ["A", "B", "H:1"]
    );
    let net = line(include_bytes!("fixtures/pass_through.zip"));
    assert!(lines(&net, json!({"feed":"line","stop":"H:1"})).is_empty());
    assert_eq!(locations(&net, json!({"date":DAY})), ["A", "B"]);
}

#[test]
fn date_and_call_restrictions_follow_only_the_selected_snapshot() {
    let net = build(&[("a.zip", BASIC), ("b.zip", LOOP)]);
    let cancelled = TripUpdate {
        trip: "T1".into(),
        cancelled: true,
        ..Default::default()
    };
    let skip = TripUpdate {
        trip: "loop".into(),
        calls: vec![CallUpdate {
            sequence: Some(15),
            stop: Some("H:1".into()),
            change: CallChange::Skip,
        }],
        ..Default::default()
    };
    let first = k::apply_trip_updates(net.network(), "a", DAY, &[cancelled]).unwrap();
    let live = Engine::new(k::apply_trip_updates(&first, "b", DAY, &[skip]).unwrap()).unwrap();
    let query = json!({"feed":"a","date":DAY});
    assert_eq!(lines(&live, query.clone()), ["R2"]);
    assert_eq!(locations(&live, query.clone()), ["B", "X"]);
    assert_eq!(lines(&net, query), ["R1", "R2"]);
    let query = json!({"feed":"b","date":DAY,"stop":"H:1"});
    assert!(lines(&live, query.clone()).is_empty());
    assert_eq!(lines(&net, query), ["L:1"]);
    assert_eq!(locations(&live, json!({"feed":"b","date":DAY})), ["A", "B"]);
    assert_eq!(
        lines(&live, json!({"feed":"b","stop":"H:1","date":20260714})),
        ["L:1"]
    );
}

#[test]
fn departures_and_periods_are_not_counted_as_templates() {
    let net = build(&[
        ("exact.zip", include_bytes!("fixtures/exact_frequency.zip")),
        ("headways.zip", include_bytes!("fixtures/headways.zip")),
    ]);
    let result = net.routes(&routes(json!({"date":DAY}))).unwrap();
    let counts = result
        .routes
        .iter()
        .map(|r| (r.feed, r.id, r.scheduled_trips, r.frequency_templates))
        .collect::<Vec<_>>();
    assert_eq!(
        counts,
        [
            ("exact", "L:1", 0, 1),
            ("headways", "R1", 0, 2),
            ("headways", "R2", 1, 0)
        ]
    );
}

#[test]
fn every_page_matches_one_scan_including_ties_and_repeated_patterns() {
    let net = build(&[
        ("z.zip", INDOOR),
        ("m.zip", BASIC),
        ("a.zip", include_bytes!("fixtures/fleet.zip")),
    ]);
    let full = net.routes(&RoutesRequest::default()).unwrap();
    let line = &full.routes[0];
    assert_eq!(
        (line.feed, line.id, line.scheduled_trips, line.patterns),
        ("a", "R1", 5, 3)
    );
    let a = net.routes(&routes(json!({"feed":"a","stop":"A"}))).unwrap();
    assert_eq!((a.routes[0].scheduled_trips, a.routes[0].patterns), (4, 2));
    for size in 1..=full.routes.len() + 1 {
        let mut q = RoutesRequest {
            max_results: Some(size),
            ..Default::default()
        };
        let mut got = Vec::new();
        loop {
            let page = net.routes(&q).unwrap();
            assert!(page.routes.len() <= size);
            got.extend(page.routes);
            assert!(got.len() <= full.routes.len());
            if page.next.is_none() {
                break;
            }
            assert_eq!(page.next.as_ref().unwrap().id, got.last().unwrap().id);
            q.after = page.next;
        }
        assert_eq!(
            serde_json::to_value(got).unwrap(),
            serde_json::to_value(&full.routes).unwrap()
        );
    }
    for query in [
        json!({}),
        json!({"date":DAY}),
        json!({"near":{"point":[-77.034,38.907],"radius_m":5000.0}}),
        json!({"text":"a"}),
    ] {
        let mut q = stops(query);
        let full = net.stops(&q).unwrap();
        assert!(
            full.stops
                .windows(2)
                .all(|p| (p[0].distance_m, p[0].feed, p[0].id)
                    < (p[1].distance_m, p[1].feed, p[1].id))
        );
        for size in 1..=full.stops.len() + 1 {
            q.max_results = Some(size);
            q.after = None;
            let mut got = Vec::new();
            loop {
                let page = net.stops(&q).unwrap();
                assert!(page.stops.len() <= size);
                got.extend(page.stops);
                assert!(got.len() <= full.stops.len());
                if page.next.is_none() {
                    break;
                }
                assert_eq!(page.next.as_ref().unwrap().id, got.last().unwrap().id);
                q.after = page.next;
            }
            assert_eq!(
                serde_json::to_value(got).unwrap(),
                serde_json::to_value(&full.stops).unwrap()
            );
        }
    }
}

#[test]
fn reject_invalid_filters_unknown_or_excluded_cursors_and_cancellation() {
    let net = line(BASIC);
    for query in [
        json!({"feed":" "}),
        json!({"text":" "}),
        json!({"date":20260229}),
        json!({"id":"X"}),
        json!({"max_results":0}),
        json!({"max_results":4097}),
        json!({"feed":"line","after":{"feed":"other","id":"A"}}),
        json!({"after":{"feed":"line","id":"missing"}}),
    ] {
        assert!(net.stops(&stops(query.clone())).is_err(), "{query}");
        assert!(net.routes(&routes(query.clone())).is_err(), "{query}");
    }
    for query in [
        json!({"stop":"A"}),
        json!({"mode":"bus"}),
        json!({"mode":"RAIL","after":{"feed":"line","id":"R1"}}),
    ] {
        assert!(net.routes(&routes(query.clone())).is_err(), "{query}");
    }
    for query in [
        json!({"route":"R1"}),
        json!({"bbox":[0.,1.,0.,0.]}),
        json!({"bbox":[-181.,0.,1.,0.]}),
        json!({"near":{"point":[1,2],"radius_m":-1}}),
        json!({"text":"Bravo","after":{"feed":"line","id":"A"}}),
        json!({"near":{"point":[0,0],"radius_m":10},"after":{"feed":"line","id":"A"}}),
    ] {
        assert!(net.stops(&stops(query.clone())).is_err(), "{query}");
    }
    let q = StopsRequest {
        near: Some(Near {
            point: Coordinate::new(0., 0.),
            radius_m: f64::NAN,
        }),
        ..Default::default()
    };
    assert!(net.stops(&q).is_err());
    assert!(serde_json::from_value::<RoutesRequest>(json!({"bbox":null})).is_err());
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(net.stops_with_cancel(&Default::default(), &cancel).is_err());
    assert!(
        net.routes_with_cancel(&Default::default(), &cancel)
            .is_err()
    );
    let streets = build(&[]);
    assert!(streets.stops(&Default::default()).is_err());
    assert!(streets.routes(&Default::default()).is_err());
}

#[test]
fn import_exclusions_explain_missing_service_without_disclosing_files() {
    let net = build(&[
        (
            "/feeds/private/check.zip",
            include_bytes!("fixtures/rejected.zip"),
        ),
        ("other.zip", BASIC),
    ]);
    let inventory = net.info();
    let reports = &inventory.dropped_trips;
    assert_eq!(reports.len(), 2);
    assert_eq!(
        (
            reports[0].feed,
            reports[0].no_stop_times,
            reports[0].negative_time
        ),
        ("check", 1, 2)
    );
    assert_eq!(
        (
            reports[1].feed,
            reports[1].no_stop_times,
            reports[1].negative_time
        ),
        ("other", 0, 0)
    );
    let body = serde_json::to_string(&inventory).unwrap();
    assert!(!body.contains("private") && !body.contains(".zip"));
    assert_eq!(lines(&net, json!({"feed":"check"})), ["R1", "R2"]);
    assert_eq!(
        locations(&net, json!({"feed":"check","route":"R1","date":DAY})),
        ["A", "X"]
    );
    assert_eq!(
        net.routes(&routes(json!({"feed":"check","id":"R1"})))
            .unwrap()
            .routes[0]
            .scheduled_trips,
        1
    );
    assert!(build(&[]).info().dropped_trips.is_empty());
}
