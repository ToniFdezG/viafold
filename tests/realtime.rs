//! Dated vehicle updates. Only synthetic identifiers and clocks are used.
use viafold::kernel::{self as k, CallChange, CallUpdate, Prediction, TripUpdate};
use viafold::{Engine, MatrixRequest, RouteRequest, TimetableRequest};

const DAY: u32 = 20260715;
const BASIC: &[u8] = include_bytes!("fixtures/fixture.zip");

fn network(feed: &[u8]) -> Engine {
    let source = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("city.zip", feed)],
        &Default::default(),
    )
    .unwrap();
    Engine::new(k::Network::from_bytes(&source.to_bytes()).unwrap()).unwrap()
}
fn matrix(net: &Engine, date: u32) -> Vec<Option<u32>> {
    let mut m: serde_json::Value = serde_json::from_str(
        include_str!("../examples/transfer.ndjson")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    m.as_object_mut().unwrap().remove("op");
    let mut q: MatrixRequest = serde_json::from_value(m).unwrap();
    q.date = date;
    q.departures_s = vec![28500];
    let mut result = Vec::new();
    net.matrix(&q, |r| {
        result.extend_from_slice(r.minutes);
        Ok(())
    })
    .unwrap();
    result
}
fn request() -> RouteRequest {
    let mut m: serde_json::Value = serde_json::from_str(
        include_str!("../examples/transfer.ndjson")
            .lines()
            .nth(1)
            .unwrap(),
    )
    .unwrap();
    m.as_object_mut().unwrap().remove("op");
    serde_json::from_value(m).unwrap()
}
fn lookup(trip: &str, date: u32) -> TimetableRequest {
    TimetableRequest {
        date,
        feed: "city".into(),
        trip: trip.into(),
        interpolation: Default::default(),
    }
}
fn trial(net: &Engine, u: TripUpdate) -> Result<Engine, String> {
    Engine::new(k::apply_trip_updates(net.network(), "city", DAY, &[u]).map_err(|e| e.to_string())?)
}
#[test]
fn delays_and_cancellations_do_not_leak_into_other_days_or_static_cache() {
    let base = network(BASIC);
    let mut q = request();
    assert_eq!(base.route(&q).unwrap().unwrap().arrival_s, 30601);
    let update = TripUpdate {
        trip: "T2".into(),
        delay_s: Some(120),
        ..Default::default()
    };
    let later = trial(&base, update).unwrap();
    let loaded = Engine::new(k::Network::from_bytes(&later.network().to_bytes()).unwrap()).unwrap();
    for net in [&later, &loaded] {
        assert!(net.route(&q).is_err());
        q.allow_estimates = true;
        let result = net.route(&q).unwrap().unwrap();
        assert_eq!(result.arrival_s, 30721);
        assert!(result.estimated);
        q.arrive_by = true;
        q.at_s = 30721;
        let back = net.route(&q).unwrap().unwrap();
        assert_eq!(back.departure_s, 28738);
        q.at_s -= 1;
        assert!(net.route(&q).unwrap().is_none());
        q = request();
        let trip = net.timetable(&lookup("T2", DAY)).unwrap().unwrap();
        assert!(trip.calls[0].board.realtime);
        assert_eq!(trip.calls[0].departure_s, 29820);
        assert_eq!(matrix(net, DAY), [Some(15), Some(37)]);
        assert_eq!(matrix(net, DAY + 1), [Some(15), Some(35)]);
    }
    let off = trial(
        &base,
        TripUpdate {
            trip: "T1".into(),
            cancelled: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(off.route(&request()).unwrap().is_none());
    assert!(off.timetable(&lookup("T1", DAY)).unwrap().is_none());
    assert_eq!(matrix(&off, DAY), [None, None]);
    assert_eq!(matrix(&off, DAY + 1), [Some(15), Some(35)]);
    assert_eq!(matrix(&base, DAY), [Some(15), Some(35)]);
    assert_eq!(base.route(&q).unwrap().unwrap().arrival_s, 30601);
}

fn call(seq: Option<u32>, stop: &str, change: CallChange) -> CallUpdate {
    CallUpdate {
        sequence: seq,
        stop: Some(stop.into()),
        change,
    }
}

#[test]
fn a_skipped_call_preserves_delay_until_the_next_no_data_marker() {
    let net = network(include_bytes!("fixtures/loop.zip"));
    let update = |calls| TripUpdate {
        trip: "loop".into(),
        route: Some("L:1".into()),
        delay_s: Some(-30),
        calls,
        ..Default::default()
    };
    let applied = trial(
        &net,
        update(vec![
            call(Some(15), "H:1", CallChange::Skip),
            call(
                Some(42),
                "A",
                CallChange::Predict {
                    arrival: Some(Prediction::Time(29290)),
                    departure: Some(Prediction::Delay(35)),
                },
            ),
            call(None, "B", CallChange::NoData),
        ]),
    )
    .unwrap();
    let trip = applied.timetable(&lookup("loop", DAY)).unwrap().unwrap();
    assert_eq!(trip.calls[0].departure_s, 28770);
    assert_eq!(trip.calls[1].arrival_s, 29010);
    assert!(!trip.calls[1].drop_off && !trip.calls[1].pickup);
    assert!(trip.calls[2].pickup);
    assert_eq!(trip.calls[2].arrival_s, 29290);
    assert_eq!(trip.calls[2].departure_s, 29345);
    assert!(!trip.calls[3].alight.realtime);
    assert_eq!(trip.calls[3].arrival_s, 30000);
    let skip = CallChange::Skip;
    for calls in [
        vec![call(None, "A", skip)],
        vec![call(Some(3), "H:1", skip)],
        vec![call(Some(42), "H:1", skip)],
        vec![call(Some(42), "A", skip), call(Some(15), "H:1", skip)],
        vec![call(
            Some(42),
            "A",
            CallChange::Predict {
                arrival: Some(Prediction::Time(0)),
                departure: None,
            },
        )],
    ] {
        assert!(trial(&net, update(calls)).is_err());
    }
    assert!(net.timetable(&lookup("loop", DAY)).unwrap().unwrap().calls[1].pickup);
}

const RT: &[u8] = include_bytes!("fixtures/delayed.pb");
const STAMP: u64 = 1784116500;

#[test]
fn independent_protobuf_clocks_alert_text_and_snapshot_identity_survive_reload() {
    let base = network(BASIC);
    let freshness = viafold::Freshness {
        as_of_s: STAMP + 57,
        max_age_s: 60,
    };
    let updated = base
        .with_realtime("city", DAY, RT, Some(freshness))
        .unwrap();
    let loaded =
        Engine::new(k::Network::from_bytes(&updated.network().to_bytes()).unwrap()).unwrap();
    for graph in [&updated, &loaded] {
        assert_eq!(graph.info().snapshots.len(), 1);
        let snap = &graph.info().snapshots[0];
        assert_eq!(snap.timestamp_s, Some(STAMP));
        // Independent digest of the complete synthetic protobuf.
        assert_eq!(
            snap.sha256,
            "7db70f8d83595a6545f1cda32dcc87b50ad737089151e12ca65988a082b5d0ac"
        );
        assert!(snap.matches(RT));
        assert!(!snap.matches(include_bytes!("fixtures/cancel.pb")));
        assert_eq!(
            (snap.changed, snap.cancelled, snap.other_dates, snap.alerts),
            (1, 0, 1, 1)
        );
        assert!(graph.with_realtime("city", DAY, RT, None).is_err());
        let alerts = graph.alerts().unwrap();
        let a = &alerts[0].alert;
        assert_eq!(a.header[0].text, "Obras");
        assert_eq!(a.header[1].language.as_deref(), Some("en"));
        assert_eq!(a.description[0].text, "Extra boarding time");
        assert_eq!(a.informed_entities[0].route_id.as_deref(), Some("R2"));
        assert_eq!(a.active_periods, [(Some(STAMP - 30), Some(STAMP + 7200))]);
        let schedule = graph.timetable(&lookup("T2", DAY)).unwrap().unwrap();
        assert_eq!(schedule.calls[0].departure_s, 29820);
        assert!(schedule.calls[0].board.realtime);
        assert_eq!(matrix(graph, DAY), [Some(15), Some(37)]);
        assert_eq!(matrix(graph, DAY + 1), [Some(15), Some(35)]);
    }
    let off = base
        .with_realtime("city", DAY, include_bytes!("fixtures/cancel.pb"), None)
        .unwrap();
    assert_eq!(matrix(&off, DAY), [None, None]);
    let loop_graph = network(include_bytes!("fixtures/loop.zip"));
    let skip = loop_graph
        .with_realtime("city", DAY, include_bytes!("fixtures/skipped.pb"), None)
        .unwrap();
    assert_eq!(skip.info().snapshots[0].skipped, 1);
    let calls = skip.timetable(&lookup("loop", DAY)).unwrap().unwrap().calls;
    assert!(calls[0].pickup);
    assert!(!calls[2].pickup);
}

#[test]
fn reject_failing_batches_stale_predictions_and_partial_protobufs_atomically() {
    let base = network(BASIC);
    for changed in [
        include_bytes!("fixtures/partial.pb").as_slice(),
        include_bytes!("fixtures/mixed.pb"),
        include_bytes!("fixtures/duplicate.pb"),
        include_bytes!("fixtures/added.pb"),
        &RT[..RT.len() - 1],
        b"",
        b"\x0a\x01\xff",
        b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\x02",
    ] {
        assert!(base.with_realtime("city", DAY, changed, None).is_err());
    }
    assert!(base.with_realtime("unknown", DAY, RT, None).is_err());
    let fresh = viafold::Freshness {
        as_of_s: STAMP,
        max_age_s: 90,
    };
    assert!(
        base.with_realtime(
            "city",
            DAY,
            include_bytes!("fixtures/no-clock.pb"),
            Some(fresh)
        )
        .is_err()
    );
    for at in [STAMP - 1, STAMP + 58, STAMP + 61] {
        let policy = viafold::Freshness {
            as_of_s: at,
            max_age_s: 60,
        };
        assert!(base.with_realtime("city", DAY, RT, Some(policy)).is_err());
    }
    assert!(base.info().snapshots.is_empty());
    assert!(base.alerts().unwrap().is_empty());
    assert_eq!(matrix(&base, DAY), [Some(15), Some(35)]);
}

#[test]
fn a_new_arrival_order_cannot_hide_the_vehicle_that_overtakes() {
    let base = network(include_bytes!("fixtures/weekday.zip"));
    let delay = || TripUpdate {
        trip: "B:1".into(),
        route: Some("L:2".into()),
        calls: vec![call(
            Some(2),
            "B",
            CallChange::Predict {
                arrival: Some(Prediction::Delay(601)),
                departure: None,
            },
        )],
        ..Default::default()
    };
    let slower = trial(&base, delay()).unwrap();
    let mut q = request();
    q.allow_estimates = true;
    // B:1 leaves first but reaches B one second later than B:2.
    let picked = slower.route(&q).unwrap().unwrap();
    assert_eq!(picked.arrival_s, 31201);
    assert!(!picked.estimated);
    assert_eq!(matrix(&slower, DAY), [Some(15), Some(45)]);
    assert_eq!(matrix(&base, DAY), [Some(15), Some(35)]);
    let t = slower.timetable(&lookup("B:1", DAY)).unwrap().unwrap();
    assert_eq!(t.calls[0].departure_s, 29700);
    assert_eq!(t.calls[1].arrival_s, 31201);
    assert!(t.calls[1].alight.realtime);
    assert!(!t.calls[0].board.realtime);
    let mut cancellation = delay();
    cancellation.trip = "B:2".into();
    cancellation.cancelled = true;
    let revised = Engine::new(
        k::apply_trip_updates(base.network(), "city", DAY, &[delay(), cancellation]).unwrap(),
    )
    .unwrap();
    assert_eq!(revised.route(&q).unwrap().unwrap().arrival_s, 31202);
}

#[test]
fn reject_ambiguous_instances_and_conflicting_vehicle_descriptors() {
    let basic = network(BASIC);
    let delay = TripUpdate {
        trip: "T1".into(),
        delay_s: Some(1),
        ..Default::default()
    };
    for change in [
        TripUpdate {
            direction: Some(1),
            ..delay.clone()
        },
        TripUpdate {
            route: Some("R2".into()),
            ..delay.clone()
        },
        TripUpdate {
            start_s: Some(28799),
            ..delay.clone()
        },
        TripUpdate {
            delay_s: Some(i32::MAX),
            ..delay.clone()
        },
        TripUpdate {
            delay_s: Some(-28801),
            ..delay.clone()
        },
        TripUpdate {
            delay_s: None,
            ..delay.clone()
        },
    ] {
        assert!(trial(&basic, change).is_err());
    }
    assert!(
        trial(
            &network(include_bytes!("fixtures/headways.zip")),
            delay.clone()
        )
        .is_err()
    );
    assert!(k::apply_trip_updates(basic.network(), "city", DAY, &[delay.clone(), delay]).is_err());
}
