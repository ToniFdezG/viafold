//! Boundary cases on a generated street grid and a public two-ride GTFS.
#[path = "support/timetable.rs"]
mod timetable;
use std::sync::OnceLock;
use viafold::Leg;
use viafold::{Coordinate, Engine, Limits, MatrixMode, MatrixRequest, RouteRequest};
use viafold_kernel::{BuildOptions, build_from_bytes};

const A: [f64; 2] = [-77.05, 38.9];
const X: [f64; 2] = [-77.04, 38.905];
const B: [f64; 2] = [-77.03, 38.91];
const W: [f64; 2] = [-77.05, 38.901];
const DAY: u32 = 20260715;
const START: u32 = 7 * 3600 + 55 * 60;

fn point(p: [f64; 2]) -> Coordinate {
    Coordinate::new(p[0], p[1])
}

fn engine() -> &'static Engine {
    static CACHE: OnceLock<Engine> = OnceLock::new();
    CACHE.get_or_init(|| {
        let graph = build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("fixture.zip", include_bytes!("fixtures/fixture.zip"))],
            &BuildOptions::default(),
        )
        .unwrap();
        Engine::new(graph).unwrap()
    })
}

fn limits() -> Limits {
    Limits {
        walk_minutes: 5,
        trip_minutes: 60,
        rides: 2,
        ..Default::default()
    }
}
fn route(at_s: u32, arrive_by: bool) -> RouteRequest {
    RouteRequest {
        mode: Default::default(),
        origin: point(A),
        destination: point(B),
        date: DAY,
        at_s,
        arrive_by,
        policy: Default::default(),
        allow_estimates: false,
        limits: limits(),
    }
}
fn matrix() -> MatrixRequest {
    MatrixRequest {
        mode: MatrixMode::Transit,
        date: DAY,
        origins: vec![point(A), point(W)],
        destinations: vec![point(X), point(B)],
        departures_s: vec![START, 28800, START],
        limits: limits(),
        cell_budget: 4,
        sampling: Default::default(),
    }
}
fn collect(engine: &Engine, q: &MatrixRequest) -> Vec<Vec<Option<u32>>> {
    let mut result = vec![];
    engine
        .matrix(q, |r| {
            assert_eq!(r.origin, result.len() % q.origins.len());
            assert_eq!(r.sample, result.len() / q.origins.len());
            assert_eq!(r.departure_s, q.departures_s[r.sample]);
            result.push(r.minutes.to_vec());
            Ok(())
        })
        .unwrap();
    result
}

#[test]
fn sparse_departures_preserve_order_missing_cells_and_repeated_times() {
    let mut q = matrix();
    let rows = collect(engine(), &q);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0], [Some(15), Some(35)]);
    assert_eq!(rows[2], [None, None]);
    assert_eq!(rows[..2], rows[4..]);
    q.cell_budget = 2;
    q.limits.threads = 2;
    assert_eq!(collect(engine(), &q), rows);
    q.limits.rides = 1;
    assert_eq!(collect(engine(), &q)[0], [Some(15), None]);
}

#[test]
fn miss_by_one_second_and_replay_both_clocks() {
    let net = engine();
    let (board, alight) = timetable::reference(false, START).unwrap();
    // The kernel accounts for a one-second connector on each side, even at
    // these stops. Its scheduled boarding test is strictly later than +60s.
    let latest = board - 61 - 1;
    let arrival = alight + 1;
    assert_eq!(timetable::reference(true, alight), Some((board, alight)));
    let backward = net.route(&route(arrival, true)).unwrap().unwrap();
    assert_eq!(backward.journey.departure_time, "07:58:58");
    let forward = net.route(&route(latest, false)).unwrap().unwrap();
    assert_eq!(forward.journey, backward.journey);
    assert!(net.route(&route(arrival - 1, true)).unwrap().is_none());
    assert!(net.route(&route(latest + 1, false)).unwrap().is_none());
    let mut one_ride = route(START, false);
    one_ride.limits.rides = 1;
    assert!(net.route(&one_ride).unwrap().is_none());
}

#[test]
fn typed_transfer_conserves_time_and_marks_the_extra_street_edge() {
    let r = engine().route(&route(START, false)).unwrap().unwrap();
    assert!(!r.estimated);
    assert_eq!(r.modes, ["WALK", "BUS", "BUS", "WALK"]);
    let j = &r.journey;
    assert_eq!(j.arrival_time, "08:30:01");
    assert_eq!(j.duration_seconds, 2101);
    assert_eq!(j.waiting_seconds, Some(599));
    assert_eq!(j.walking_seconds, Some(2));
    assert_eq!(j.riding_seconds, Some(1500));
    assert_eq!(j.transfers, Some(1));
    let [
        Leg::Walk(first),
        Leg::Transit(one),
        Leg::Transit(two),
        Leg::Walk(_),
    ] = j.legs.as_slice()
    else {
        panic!("missing transfer")
    };
    assert_eq!(one.departure_time.as_deref(), Some("08:00:00"));
    assert_eq!(two.arrival_time.as_deref(), Some("08:30:00"));
    assert_eq!(one.to.stop, two.from.stop);
    assert_eq!(one.route.id.as_ref().unwrap().id, "R1");
    assert_eq!(two.trip.as_ref().unwrap().id, "T2");
    assert_eq!(two.trip.as_ref().unwrap().feed.as_deref(), Some("fixture"));
    assert_eq!(r.omitted_walk_shapes, [0]);
    assert_eq!(first.from.coordinate, Some(point(A)));
    assert!(first.geometry.is_none() && first.distance_meters.is_none());
}

#[test]
fn walking_matrix_and_deadline_keep_different_resolutions() {
    let mut q = matrix();
    q.departures_s.truncate(1);
    q.mode = MatrixMode::Walk;
    q.destinations = vec![point(W), point(B)];
    assert_eq!(collect(engine(), &q)[0], [Some(1), None]);
    let mut r = route(START, false);
    r.destination = point(W);
    let walk = engine().route(&r).unwrap().unwrap();
    assert_eq!(walk.journey.duration_seconds, 112);
    r.arrive_by = true;
    r.at_s = START + 112;
    assert_eq!(engine().route(&r).unwrap().unwrap().journey, walk.journey);
}

#[test]
fn reject_invalid_work_before_emitting_results_and_stop_on_sink_failure() {
    let net = engine();
    let mut q = matrix();
    q.departures_s.push(86400);
    assert!(net.matrix(&q, |_| panic!("invalid request")).is_err());
    q = matrix();
    q.origins[1] = Coordinate::new(0.0, 91.0);
    assert!(net.matrix(&q, |_| panic!("invalid point")).is_err());
    q = matrix();
    q.cell_budget = 1;
    assert!(
        net.matrix(&q, |_| panic!("insufficient cell budget"))
            .is_err()
    );
    let mut calls = 0;
    assert_eq!(
        net.matrix(&matrix(), |_| {
            calls += 1;
            Err("cancelled".into())
        }),
        Err("cancelled".into())
    );
    assert_eq!(calls, 1);
    let mut r = route(START, false);
    r.date = 20260230;
    assert!(net.route(&r).is_err());
    r.date = 19990101;
    assert!(net.route(&r).is_err());
    r.date = DAY;
    r.limits.threads = 0;
    assert!(net.route(&r).is_err());
}

#[test]
fn seeded_frequency_matrices_are_invariant_to_chunking_and_threads() {
    let engine = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("headways.zip", include_bytes!("fixtures/headways.zip"))],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut q = matrix();
    q.origins = vec![point(A), point(W), point(X), point(B)];
    q.departures_s = vec![START, START + 60];
    q.cell_budget = 8;
    let a = collect(&engine, &q);
    assert!(a.iter().flatten().any(|v| v.is_some_and(|t| t > 0)));
    q.cell_budget = 4;
    q.limits.threads = 2;
    assert_eq!(collect(&engine, &q), a);
    q.departures_s.truncate(1);
    assert_eq!(collect(&engine, &q), a[..4]);
    // This pair uses a frequency template. A matrix draw cannot certify
    // the exact boarding time of a vehicle on a headway-based service.
    let mut r = RouteRequest {
        mode: Default::default(),
        origin: point(A),
        destination: point(X),
        date: q.date,
        at_s: q.departures_s[0],
        limits: limits(),
        arrive_by: false,
        policy: Default::default(),
        allow_estimates: false,
    };
    assert!(engine.route(&r).unwrap_err().contains("estimated"));
    r.allow_estimates = true;
    let candidate = engine.route(&r).unwrap().unwrap();
    assert!(candidate.estimated);
    assert!(candidate.journey.legs.iter().any(|leg| matches!(leg,
        Leg::Transit(t) if t.quality.schedule == viafold::model::ScheduleQuality::SourceTimeLimitations
    )));
}

#[test]
fn latest_departure_matches_exhaustive_forward_probe() {
    // All feasible departures are within this short interval. Cover the
    // second before the deadline, the exact deadline and a looser one.
    let engine = engine();
    for deadline in [30600, 30601, 30659] {
        let duration = 32 * 60;
        let mut backward = route(deadline, true);
        backward.limits.trip_minutes = 32;
        let actual = engine.route(&backward).unwrap().map(|x| x.journey);
        let mut expected = None;
        // The known trip only boards at 08:00, limiting enumeration.
        for at in (deadline - duration..=28800).rev() {
            let mut forward = route(at, false);
            forward.limits.trip_minutes = 32;
            if let Some(result) = engine.route(&forward).unwrap()
                && result.journey.duration_seconds + i64::from(at) <= i64::from(deadline)
            {
                expected = Some(result.journey);
                break;
            }
        }
        assert_eq!(actual, expected);
    }
}

fn evidence() -> Engine {
    Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("evidence.zip", include_bytes!("fixtures/evidence.zip"))],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn strict_search_can_board_a_later_published_vehicle() {
    let net = evidence();
    let mut q = route(START, false);
    q.limits.walk_minutes = 1;
    q.origin = point(W);
    q.destination = point(X);
    let r = net.route(&q).unwrap().unwrap();
    assert_eq!(r.journey.arrival_time, "08:15:01");
    assert!(!r.estimated);
    let Leg::Transit(t) = &r.journey.legs[1] else {
        panic!("no ride")
    };
    assert_eq!(t.trip.as_ref().unwrap().id, "T3");
    assert_eq!(t.service.as_ref().unwrap().id, "WKD");
    assert_eq!(t.from.name.as_deref(), Some("Market"));
    assert_eq!(t.route.short_name.as_deref(), Some("R1"));
    assert_eq!(t.headsign.as_deref(), Some("Park"));
    q.allow_estimates = true;
    let r = net.route(&q).unwrap().unwrap();
    assert_eq!(r.journey.arrival_time, "08:10:02");
    assert!(r.estimated);
    q.origin = point(X);
    q.destination = point(B);
    assert!(net.route(&q).unwrap().unwrap().estimated);
    q.allow_estimates = false;
    assert!(net.route(&q).is_err());
}

#[test]
fn station_access_and_event_provenance_survive_reload_and_deadline() {
    let graph = build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("evidence.zip", include_bytes!("fixtures/evidence.zip"))],
        &BuildOptions::default(),
    )
    .unwrap();
    let bytes = graph.to_bytes();
    let loaded = viafold_kernel::Network::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_bytes(), bytes);
    for graph in [graph, loaded] {
        let net = Engine::new(graph).unwrap();
        let mut q = route(8 * 3600 + 10 * 60 + 2, true);
        q.origin = point(W);
        q.destination = point(X);
        q.limits.walk_minutes = 3;
        q.allow_estimates = true;
        q.policy.subway_access_s = 120;
        q.policy.interpolation = viafold::Interpolation::EqualStops;
        q.policy.board_slack_s = 0;
        let r = net.route(&q).unwrap().unwrap();
        assert_eq!(r.journey.departure_time, "08:02:59");
        assert_eq!(r.journey.walking_seconds, Some(122));
        let Leg::Transit(t) = &r.journey.legs[1] else {
            panic!("no ride")
        };
        assert_eq!(t.departure_time.as_deref(), Some("08:05:00"));
        assert_eq!(t.trip.as_ref().unwrap().id, "T1");
        assert_eq!(t.headsign.as_deref(), Some("Central"));
        assert_eq!(
            t.quality.board.unwrap().interpolation,
            Some(viafold::Interpolation::EqualStops)
        );
        assert!(t.quality.board.unwrap().missing);
        assert!(t.quality.board.unwrap().approximate);
        assert!(!t.quality.alight.unwrap().missing);
        q.at_s = 8 * 3600 + 2 * 60 + 59;
        q.arrive_by = false;
        assert_eq!(net.route(&q).unwrap().unwrap().journey, r.journey);
        q.at_s += 1;
        assert_eq!(
            net.route(&q).unwrap().unwrap().journey.arrival_time,
            "08:15:01"
        );
        q.limits.walk_minutes = 2;
        assert!(net.route(&q).unwrap().is_none());
    }
}

#[test]
fn first_board_transfer_and_direct_walk_have_independent_limits() {
    let net = engine();
    let mut q = route(8 * 3600 - 1, false);
    q.policy.board_slack_s = 0;
    q.policy.transfer_slack_s = 300;
    assert!(net.route(&q).unwrap().is_some());
    q.policy.transfer_slack_s += 1;
    assert!(net.route(&q).unwrap().is_none());
    q.policy.transfer_slack_s = 0;
    q.policy.board_slack_s = 1;
    assert!(net.route(&q).unwrap().is_none());
    q.destination = point(W);
    q.policy.direct_walk_s = Some(111);
    assert!(net.route(&q).unwrap().is_none());
    q.policy.direct_walk_s = Some(112);
    assert!(net.route(&q).unwrap().is_some());
}

#[test]
fn shared_preparation_does_not_mix_modes_calendars_or_policies() {
    use viafold_kernel::{Network, TransitMode, TripOptionsParams, trip_options};
    let fresh = || {
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("evidence.zip", include_bytes!("fixtures/evidence.zip"))],
            &BuildOptions::default(),
        )
        .unwrap()
    };
    let shared = fresh();
    let saved = shared.to_bytes();
    let plan = |net: &Network, mask: usize| {
        let mut p = TripOptionsParams::default();
        p.date = if mask & 1 == 0 { DAY } else { 20260718 };
        p.departure_time = START as i32;
        p.time_window = 1;
        p.max_walk_time = if mask & 2 == 0 { 1 } else { 3 };
        p.walk_speed = if mask & 4 == 0 { 3.6 } else { 4.5 };
        p.timing.equal_stops = mask & 8 != 0;
        p.timing.allow_estimates = mask & 16 != 0;
        p.timing.subway_access_s = if mask & 32 == 0 { 0 } else { 120 };
        p.transit_modes = if mask & 64 == 0 {
            TransitMode::ALL.to_vec()
        } else {
            vec![TransitMode::Bus]
        };
        trip_options(net, &[(W[1], W[0])], &[(X[1], X[0])], &p).unwrap()
    };
    let masks = [
        0, 16, 24, 16, 24, 64, 28, 30, 31, 16, 56, 58, 18, 26, 10, 26, 0, 24, 88, 0,
    ];
    for mask in masks {
        let cold = Network::from_bytes(&saved).unwrap();
        assert_eq!(plan(&shared, mask), plan(&cold, mask), "mask {mask}");
    }
    assert_eq!(saved, shared.to_bytes());
    std::thread::scope(|scope| {
        for &mask in &masks[..6] {
            let router = &shared;
            let expected = plan(router, mask);
            let plan = &plan;
            scope.spawn(move || {
                for _ in 0..4 {
                    assert_eq!(plan(router, mask), expected);
                }
            });
        }
    });
}

#[test]
fn a_signal_or_a_corner_can_change_the_vehicle_that_is_feasible() {
    let net = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/junction.osm.pbf"),
            &[(
                "interchange.zip",
                include_bytes!("fixtures/interchange.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut q = route(START, false);
    q.limits.walk_minutes = 6;
    q.policy.transfer_slack_s = 0;
    assert_eq!(
        net.route(&q).unwrap().unwrap().journey.arrival_time,
        "08:30:01"
    );
    q.destination = point([-77.05, 38.902]);
    let legacy = net.route(&q).unwrap().unwrap().journey.duration_seconds;
    assert_eq!(legacy, 224);
    q.policy = serde_json::from_str(r#"{"walk_intersections":true,"transfer_slack_s":0}"#).unwrap();
    let base = engine()
        .route(&q)
        .unwrap()
        .unwrap()
        .journey
        .duration_seconds;
    assert_eq!(base, 223);
    let duration = net.route(&q).unwrap().unwrap().journey.duration_seconds;
    assert_eq!(duration, base + 15);
    let mut vehicle_only = route(START, false);
    vehicle_only.origin = point([-77.048, 38.900]);
    vehicle_only.destination = point([-77.048, 38.902]);
    vehicle_only.policy.walk_intersections = true;
    let regular = engine()
        .route(&vehicle_only)
        .unwrap()
        .unwrap()
        .journey
        .duration_seconds;
    assert_eq!(regular, 223);
    assert_eq!(
        net.route(&vehicle_only)
            .unwrap()
            .unwrap()
            .journey
            .duration_seconds,
        regular
    );
    q.destination = point(B);
    let forward = net.route(&q).unwrap().unwrap().journey;
    assert_eq!(forward.arrival_time, "08:35:01");
    let Leg::Transit(last) = &forward.legs[3] else {
        panic!("no connection")
    };
    assert_eq!(last.trip.as_ref().unwrap().id, "T4");
    q.at_s = 8 * 3600 + 30 * 60 + 1;
    q.arrive_by = true;
    assert!(net.route(&q).unwrap().is_none());
    q.at_s += 300;
    assert_eq!(
        net.route(&q).unwrap().unwrap().journey.arrival_time,
        "08:35:01"
    );
}

#[test]
fn dated_vehicle_inspection_distinguishes_template_offsets_from_clocks() {
    let net = evidence();
    let mut q = viafold::TimetableRequest {
        date: DAY,
        feed: "evidence".into(),
        trip: "T1".into(),
        interpolation: viafold::Interpolation::Distance,
    };
    assert_eq!(net.info().linked_stops, 4);
    let scheduled = net.timetable(&q).unwrap().unwrap();
    assert_eq!(scheduled.clock, "service_day");
    assert_eq!(scheduled.calls[1].stop, "M");
    assert!(scheduled.calls[1].arrival_s < 8 * 3600 + 5 * 60);
    assert!(scheduled.calls[1].alight.missing);
    assert!(!scheduled.calls[2].alight.missing);
    q.interpolation = viafold::Interpolation::EqualStops;
    let even = net.timetable(&q).unwrap().unwrap();
    assert_eq!(even.calls[1].departure_s, 8 * 3600 + 5 * 60);
    assert_eq!(even.calls[2].arrival_s, scheduled.calls[2].arrival_s);
    q.date = 20260718;
    assert!(net.timetable(&q).unwrap().is_none());
    q.date = DAY;
    q.feed = "headways".into();
    assert!(net.timetable(&q).is_err());
    let h = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("headways.zip", include_bytes!("fixtures/headways.zip"))],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap();
    let template = h.timetable(&q).unwrap().unwrap();
    assert_eq!(template.clock, "template_offset");
    assert_eq!(template.calls[0].arrival_s, 0);
    assert!(
        template
            .periods
            .iter()
            .any(|p| p.headway_s == 300 && !p.exact)
    );
}

#[test]
fn explicit_metro_reference_only_affects_opted_in_detailed_walks() {
    let graph = build_from_bytes(
        include_bytes!("fixtures/junction.osm.pbf"),
        &[("evidence.zip", include_bytes!("fixtures/evidence.zip"))],
        &BuildOptions::default(),
    )
    .unwrap();
    let loaded = viafold_kernel::Network::from_bytes(&graph.to_bytes()).unwrap();
    for g in [graph, loaded] {
        let net = Engine::new(g).unwrap();
        let index = net
            .timetable(&viafold::TimetableRequest {
                date: DAY,
                feed: "evidence".into(),
                trip: "T1".into(),
                interpolation: Default::default(),
            })
            .unwrap()
            .unwrap();
        assert_eq!(index.calls[1].metro_node, Some(201));
        assert_eq!(index.calls[2].metro_node, None);
        let mut r = route(START, false);
        r.origin = point(W);
        r.destination = point(X);
        r.policy.subway_access_s = 120;
        r.limits.walk_minutes = 1;
        r.allow_estimates = true;
        assert!(net.route(&r).unwrap().is_none());
        r.policy.osm_boarding_links = true;
        assert!(net.route(&r).unwrap().is_some());
        r.policy.osm_boarding_links = false;
        assert!(net.route(&r).unwrap().is_none());
    }
}

#[test]
fn streets_do_not_depend_on_service_and_modes_are_explicit() {
    let net = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(net.info().feeds.is_empty());
    assert!(net.route(&route(START, false)).is_err());
    for (mode, wire) in [("walk", "WALK"), ("bike", "BICYCLE"), ("drive", "CAR")] {
        let q:RouteRequest=serde_json::from_value(serde_json::json!({
            "date":20260718,"mode":mode,"at_s":START,"origin":A,"destination":X,"limits":{"walk_minutes":30}
        })).unwrap();
        let trip = net.route(&q).unwrap().unwrap();
        assert_eq!(trip.modes, [wire]);
        let j = trip.journey;
        assert_eq!(j.boardings, 0);
        assert!(j.duration_seconds > 0);
        assert_eq!(
            j.walking_seconds.unwrap()
                + j.cycling_seconds.unwrap_or(0)
                + j.driving_seconds.unwrap_or(0),
            j.duration_seconds
        );
        let mut m = matrix();
        m.mode = serde_json::from_value(serde_json::json!(mode)).unwrap();
        m.limits.walk_minutes = 30;
        m.date = q.date;
        m.departures_s.truncate(1);
        assert!(collect(&net, &m)[0][0].is_some());
        let latest = RouteRequest {
            at_s: q.at_s + j.duration_seconds as u32,
            arrive_by: true,
            ..q
        };
        assert_eq!(net.route(&latest).unwrap().unwrap().journey, j);
    }
}

#[test]
fn endpoint_distance_and_vehicle_filters_apply_to_both_apis() {
    let bad = point([-77.051, 38.9]);
    let q = viafold::SnapRequest {
        mode: MatrixMode::Transit,
        points: vec![bad, point(A), bad, point([0., 0.])],
    };
    let projections = engine().snap(&q).unwrap();
    assert!(projections[0].unwrap().gap_m > 70.);
    assert_eq!(projections[0].unwrap().gap_m, projections[2].unwrap().gap_m);
    assert!(projections[3].is_none());
    let mut r = route(START, false);
    r.origin = bad;
    let trip = engine().route(&r).unwrap().unwrap();
    assert!(trip.snaps[0].gap_m > 70.);
    r.limits.max_snap_m = Some(20.);
    assert!(engine().route(&r).unwrap().is_none());
    let mut m = matrix();
    m.origins[1] = bad;
    m.limits = r.limits.clone();
    assert_eq!(collect(engine(), &m)[1], [None, None]);
    m.origins[1] = point(A);
    m.destinations[0] = bad;
    assert_eq!(collect(engine(), &m)[0], [None, Some(35)]);
    r.origin = point(A);
    r.limits.transit_modes = Some(vec!["RAIL".into()]);
    assert!(engine().route(&r).unwrap().is_none());
    m.limits = r.limits.clone();
    assert_eq!(collect(engine(), &m)[0], [None, None]);
    r.limits.transit_modes = Some(vec!["BUS".into()]);
    assert!(engine().route(&r).unwrap().is_some());
    r.limits.transit_modes = Some(vec!["NOT_A_MODE".into()]);
    assert!(engine().route(&r).is_err());
    r.limits.transit_modes = None;
    r.limits.max_snap_m = Some(f64::NAN);
    assert!(engine().route(&r).is_err());
}

#[test]
fn plans_keep_only_real_time_walk_and_transfer_tradeoffs() {
    let mut q = route(START, false);
    q.limits.walk_minutes = 60;
    let options = engine().plan(&q, 8).unwrap();
    assert!(options.len() >= 2);
    assert_eq!(
        options[0].journey,
        engine().route(&q).unwrap().unwrap().journey
    );
    assert!(options.iter().any(|o| o.journey.transfers == Some(0)));
    for (i, c) in options.iter().enumerate() {
        let a = &c.journey;
        for b in options.iter().skip(i + 1).map(|o| &o.journey) {
            assert!(a.duration_seconds <= b.duration_seconds);
            assert!(b.walking_seconds < a.walking_seconds || b.transfers < a.transfers);
        }
    }
    assert!(engine().plan(&q, 0).is_err());
    assert!(engine().plan(&q, 17).is_err());
    q.arrive_by = true;
    q.at_s = 30601;
    let options = engine().plan(&q, 8).unwrap();
    let latest = engine().route(&q).unwrap().unwrap().journey.departure_time;
    assert!(!options.is_empty());
    assert!(options.iter().all(
        |c| c.journey.departure_time == latest && c.journey.arrival_time.as_str() <= "08:30:01"
    ));
}

#[test]
fn detailed_street_clock_rounds_at_the_leg_boundary() {
    // Ten edges of 0.001 degrees, northbound, one metre per second.
    // The true length is about 1112 m. Rounding each edge costs 1120 s.
    let mut q = route(START, false);
    q.mode = MatrixMode::Walk;
    q.limits.walk_minutes = 20;
    q.origin = point(A);
    q.destination = point([-77.05, 38.91]);
    q.policy.walk_intersections = true;
    let j = engine().route(&q).unwrap().unwrap().journey;
    assert!((1111..=1114).contains(&j.duration_seconds), "{j:?}");
    q.arrive_by = true;
    q.at_s += j.duration_seconds as u32;
    assert_eq!(engine().route(&q).unwrap().unwrap().journey, j);
}

#[test]
fn sampling_orders_percentiles_and_accounts_for_every_cell() {
    let mut q = matrix();
    q.sampling = viafold::Sampling {
        window_minutes: 4,
        draws_per_minute: 3,
        percentiles: vec![90, 10, 50],
    };
    assert!(engine().matrix(&q, |_| panic!()).is_err());
    q.cell_budget = 6;
    let run = |q: &MatrixRequest| {
        let mut rows = Vec::new();
        engine()
            .matrix(q, |r| {
                rows.push((r.sample, r.origin, r.percentile, r.minutes.to_vec()));
                Ok(())
            })
            .unwrap();
        rows
    };
    let rows = run(&q);
    assert_eq!(rows.len(), 18);
    assert_eq!(rows[0], (0, 0, 10, vec![Some(12), Some(32)]));
    for part in rows.chunks(3) {
        assert_eq!(part.iter().map(|r| r.2).collect::<Vec<_>>(), [10, 50, 90]);
        for j in 0..2 {
            let time = |k: usize| part[k].3[j].unwrap_or(u32::MAX);
            assert!(time(0) <= time(1) && time(1) <= time(2));
        }
    }
    q.cell_budget = 12;
    q.limits.threads = 2;
    assert_eq!(rows, run(&q));
    q.sampling.percentiles = vec![50, 50];
    assert!(engine().matrix(&q, |_| panic!()).is_err());
    q.sampling.percentiles = vec![0];
    assert!(engine().matrix(&q, |_| panic!()).is_err());
    q.sampling.percentiles = vec![50];
    q.departures_s = vec![86399];
    assert!(engine().matrix(&q, |_| panic!()).is_err());
    q.mode = MatrixMode::Bike;
    q.departures_s = vec![0];
    assert!(engine().matrix(&q, |_| panic!()).is_err());
}

#[test]
fn frequency_percentiles_are_reproducible_across_stream_chunks() {
    let net = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("headways.zip", include_bytes!("fixtures/headways.zip"))],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut q = matrix();
    q.sampling = viafold::Sampling {
        window_minutes: 10,
        draws_per_minute: 6,
        percentiles: vec![10, 50, 90],
    };
    q.cell_budget = 6;
    let run = |q: &MatrixRequest| {
        let mut rows = Vec::new();
        net.matrix(q, |r| {
            assert!(r.network_has_frequencies);
            rows.push((r.origin, r.percentile, r.minutes.to_vec()));
            Ok(())
        })
        .unwrap();
        rows
    };
    let reference = run(&q);
    assert_eq!(reference.len(), 18);
    assert_eq!(reference[..6], reference[12..]);
    assert!(reference.chunks(3).any(|p| p[0].2 != p[2].2));
    q.cell_budget = 12;
    q.limits.threads = 2;
    assert_eq!(reference, run(&q));
    q.limits.max_snap_m = Some(0.);
    q.destinations[0] = point([0.0, 0.0]);
    assert!(run(&q).iter().all(|r| r.2[0].is_none()));
}

#[test]
fn weighted_accessibility_filters_before_reducing_and_keeps_seconds() {
    let mut q = viafold::AccessibilityRequest {
        query: matrix(),
        opportunities: vec![vec![3., 5.], vec![0., 1.]],
        cutoffs: vec![36, 15, 16, 35],
        decay: Default::default(),
    };
    q.query.cell_budget = 8;
    let run = |q: &viafold::AccessibilityRequest| {
        let mut rows = Vec::new();
        engine()
            .accessibility(q, |r| {
                assert_eq!(r.cutoffs, [15, 16, 35, 36]);
                rows.push((r.opportunity, r.values.map(|v| v.to_vec())));
                Ok(())
            })
            .unwrap();
        rows
    };
    let rows = run(&q);
    assert_eq!(rows.len(), 12);
    assert_eq!(rows[0], (0, Some(vec![0., 3., 3., 8.])));
    assert_eq!(rows[1], (1, Some(vec![0., 0., 0., 1.])));
    assert_eq!(rows[4], (0, Some(vec![0.; 4])));
    q.query.limits.max_snap_m = Some(30.);
    q.query.origins[1] = point([0., 0.]);
    q.query.destinations[0] = point([0., 0.]);
    let filtered = run(&q);
    assert_eq!(filtered[0], (0, Some(vec![0., 0., 0., 5.])));
    assert_eq!(filtered[2], (0, None));
    q.query.mode = MatrixMode::Bike;
    q.query.departures_s.truncate(1);
    q.decay = viafold::Decay::Exponential;
    let values = run(&q)[0].1.clone().unwrap();
    assert!(values.iter().all(|x| *x > 0. && *x < 5.));
    assert!(values.windows(2).all(|a| a[0] < a[1]));
    q.opportunities[1][0] = -1.;
    assert!(engine().accessibility(&q, |_| panic!()).is_err());
    q.opportunities[1][0] = 1.;
    let mut seen = 0;
    assert!(
        engine()
            .accessibility(&q, |_| {
                seen += 1;
                Err("stop".into())
            })
            .is_err()
    );
    assert_eq!(seen, 1);
}

#[test]
fn accessibility_rejects_bad_decay_and_preserves_groups_across_percentiles() {
    let mut q = viafold::AccessibilityRequest {
        query: matrix(),
        opportunities: vec![vec![100., 2.]],
        cutoffs: vec![16, 45],
        decay: viafold::Decay::Linear { width_minutes: 10 },
    };
    q.query.sampling = viafold::Sampling {
        window_minutes: 5,
        draws_per_minute: 1,
        percentiles: vec![10, 90],
    };
    let mut data = Vec::new();
    engine()
        .accessibility(&q, |r| {
            data.push((r.percentile, r.values.unwrap().to_vec()));
            Ok(())
        })
        .unwrap();
    assert_eq!(data.len(), 12);
    assert_eq!(data[0].0, 10);
    assert_eq!(data[1].0, 90);
    assert!(data[0].1[0] > data[1].1[0]);
    assert_eq!(data[0].1[1], 102.);
    q.decay = viafold::Decay::FixedExponential { rate: 0.0005 };
    assert!(engine().accessibility(&q, |_| panic!()).is_err());
    q.cutoffs = vec![0];
    engine()
        .accessibility(&q, |r| {
            assert_eq!(r.cutoffs, [0]);
            assert!(r.values.unwrap()[0] < 102.);
            Ok(())
        })
        .unwrap();
    q.decay = viafold::Decay::Logistic {
        standard_deviation_minutes: 0.,
    };
    q.cutoffs = vec![16];
    assert!(engine().accessibility(&q, |_| panic!()).is_err());
}

#[test]
fn reach_returns_nested_closed_geojson_with_direction_and_guards() {
    let mut q = viafold::ReachRequest {
        date: DAY,
        mode: MatrixMode::Transit,
        origin: point(A),
        at_s: START,
        cutoffs: vec![5, 40],
        zoom: 12,
        limits: limits(),
        sampling: Default::default(),
    };
    q.sampling.percentiles = vec![90, 10];
    let result = engine().reach(&q).unwrap();
    let geo = serde_json::to_value(&result.collection).unwrap();
    assert_eq!(geo["type"], "FeatureCollection");
    let records = geo["features"].as_array().unwrap();
    assert_eq!(records.len(), 4);
    assert_eq!(records[0]["properties"]["percentile"], 10);
    assert_eq!(records[0]["properties"]["cutoff_minutes"], 40);
    for f in records {
        assert_eq!(f["type"], "Feature");
        assert_eq!(f["geometry"]["type"], "MultiPolygon");
        let polygons = f["geometry"]["coordinates"].as_array().unwrap();
        assert!(!polygons.is_empty());
        for p in polygons {
            for (i, r) in p.as_array().unwrap().iter().enumerate() {
                let ring = r.as_array().unwrap();
                assert!(ring.len() >= 4);
                assert_eq!(ring.first(), ring.last());
                let x = |p: &serde_json::Value| p[0].as_f64().unwrap() + 77.05;
                let y = |p: &serde_json::Value| p[1].as_f64().unwrap() - 38.90;
                assert!(ring.iter().all(|p| x(p).abs() < 0.03 && y(p).abs() < 0.02));
                let area = ring
                    .windows(2)
                    .map(|p| x(&p[0]) * y(&p[1]) - x(&p[1]) * y(&p[0]))
                    .sum::<f64>();
                assert_eq!(area > 0., i == 0);
                assert!(area != 0.);
            }
        }
    }
    q.sampling = Default::default();
    q.cutoffs = vec![4];
    for mode in [MatrixMode::Drive, MatrixMode::Walk, MatrixMode::Bike] {
        q.mode = mode;
        let area = engine().reach(&q).unwrap();
        assert_eq!(area.collection.features.len(), 1);
    }
    q.zoom = 15;
    assert!(engine().reach(&q).is_err());
    q.zoom = 10;
    q.cutoffs = vec![4, 4];
    assert!(engine().reach(&q).is_err());
    q.cutoffs = vec![1];
    q.origin = point([0., 0.]);
    assert!(engine().reach(&q).is_err());
}

#[test]
fn endpoint_walk_can_be_longer_without_extending_transit_connections() {
    // At 1 m/s this straight walk takes about 1,112 s across ten street segments.
    let mut q = route(START, false);
    q.destination = point([-77.05, 38.91]);
    q.policy.walk_intersections = true;
    q.limits.walk_minutes = 5;
    assert!(engine().route(&q).unwrap().is_none());
    q.policy.direct_walk_s = Some(1200);
    for mode in [MatrixMode::Transit, MatrixMode::Walk] {
        q.mode = mode;
        q.arrive_by = false;
        q.at_s = START;
        let a = engine().route(&q).unwrap().unwrap();
        assert_eq!(a.modes, ["WALK"]);
        let t = u32::try_from(a.journey.duration_seconds).unwrap();
        assert!((1111..=1114).contains(&t));
        q.at_s += t;
        q.arrive_by = true;
        q.policy.direct_walk_s = Some(t - 1);
        assert!(engine().route(&q).unwrap().is_none());
        q.policy.direct_walk_s = Some(t);
        assert_eq!(engine().route(&q).unwrap().unwrap().journey, a.journey);
    }
    // A boarding stop 112 s away is still outside a 60-second access budget.
    let mut q = route(START, false);
    q.origin = point(W);
    q.limits.walk_minutes = 1;
    q.policy.direct_walk_s = Some(1200);
    assert!(engine().route(&q).unwrap().is_none());
    q.limits.walk_minutes = 2;
    assert!(engine().route(&q).unwrap().is_some());
}

#[test]
fn scheduled_visits_respect_stays_bounds_and_order_in_both_directions() {
    // Split the connection at X into two independent journeys and a visit.
    let mut q: viafold::ViaRequest = serde_json::from_value(serde_json::json!({
        "query":{"origin":A,"destination":B,"date":DAY,"at_s":START,
            "limits":{"walk_minutes":5,"trip_minutes":60,"rides":1}},
        "visits":[{"point":X,"stay_s":210,"start_from_s":29410,"start_by_s":29420}]
    }))
    .unwrap();
    let forward = engine().via(&q).unwrap().unwrap();
    assert_eq!(forward.segments.len(), 2);
    assert_eq!(forward.visits.len(), 1);
    let at = &forward.visits[0];
    assert_eq!(
        (at.arrival_s, at.start_s, at.end_s, at.departure_s),
        (29401, 29410, 29620, 29620)
    );
    assert_eq!((forward.departure_s, forward.arrival_s), (START, 30601));
    assert!(!forward.estimated);
    q.query.at_s = 30601;
    q.query.arrive_by = true;
    let back = engine().via(&q).unwrap().unwrap();
    let v = &back.visits[0];
    assert_eq!(
        (v.arrival_s, v.start_s, v.end_s, v.departure_s),
        (29401, 29420, 29630, 29638)
    );
    assert_eq!((back.departure_s, back.arrival_s), (28738, 30601));
    assert_eq!(back.segments[0].arrival_s, v.arrival_s);
    assert_eq!(back.segments[1].departure_s, v.departure_s);
    q.visits[0].stay_s = 228;
    assert!(engine().via(&q).unwrap().is_some());
    q.visits[0].stay_s += 1;
    assert!(engine().via(&q).unwrap().is_none());
    q.query.arrive_by = false;
    q.query.at_s = START;
    assert!(engine().via(&q).unwrap().is_none());
    q.visits[0].start_by_s = Some(29409);
    assert!(engine().via(&q).is_err());
    q.visits.clear();
    assert!(engine().via(&q).is_err());
}

#[test]
fn a_longer_endpoint_allowance_does_not_leak_into_intermediate_segments() {
    let mut q: viafold::ViaRequest = serde_json::from_value(serde_json::json!({
        "query":{"origin":A,"destination":B,"date":DAY,"at_s":START,"mode":"walk",
        "limits":{"walk_minutes":3,"trip_minutes":60}},
        "endpoint_walk_s":1500,
        "visits":[{"point":[-77.05,38.909],"stay_s":30},{"point":[-77.04,38.909],"stay_s":60}]
    }))
    .unwrap();
    assert!(engine().via(&q).unwrap().is_none());
    q.query.limits.walk_minutes = 16;
    let day = engine().via(&q).unwrap().unwrap();
    assert_eq!(day.segments.len(), 3);
    assert_eq!(day.visits[0].end_s - day.visits[0].start_s, 30);
    assert_eq!(day.visits[1].end_s - day.visits[1].start_s, 60);
    assert!(day.segments[0].journey.duration_seconds > 16 * 60);
    q.query.arrive_by = true;
    q.query.at_s = day.arrival_s;
    let replay = engine().via(&q).unwrap().unwrap();
    assert_eq!(replay.departure_s, START);
    q.visits[1].point = point([0., 91.]);
    assert!(engine().via(&q).is_err());
}

#[test]
fn transit_retains_the_exact_direct_walk_including_ties_and_endpoint_splits() {
    // The only service is a bus. Selecting rail leaves the full transit
    // preparation in place but only a direct walk can win.
    let net = engine();
    let mut matched = 0;
    let mut missing = 0;
    for start in [A, X, [-77.04965, 38.9]] {
        for end in [start, W, X, [-77.04955, 38.9], [-77.045, 38.9025], B] {
            for (walk_minutes, direct) in [
                (1, None),
                (3, Some(0)),
                (2, Some(112)),
                (1, Some(1800)),
                (20, None),
            ] {
                for reverse in [true, false] {
                    for turns in [true, false] {
                        let mut q = route(START, reverse);
                        q.origin = point(start);
                        q.destination = point(end);
                        q.limits.walk_minutes = walk_minutes;
                        q.policy.direct_walk_s = direct;
                        q.policy.walk_intersections = turns;
                        q.mode = viafold::TravelMode::Walk;
                        let expected = net.route(&q).unwrap();
                        if expected.is_some() {
                            matched += 1;
                        } else {
                            missing += 1;
                        }
                        q.mode = viafold::TravelMode::Transit;
                        q.limits.transit_modes = Some(vec!["RAIL".into()]);
                        let actual = net.route(&q).unwrap();
                        assert_eq!(
                            serde_json::to_value(actual).unwrap(),
                            serde_json::to_value(expected).unwrap(),
                            "{q:?}"
                        );
                    }
                }
            }
        }
    }
    assert!(matched > 0 && missing > 0);
}

#[test]
fn latest_route_replays_the_same_journey_on_every_service_kind() {
    use viafold::FrequencyWait::{FullHeadway, HalfHeadway};
    let mut witnesses = 0;
    for feed in [
        include_bytes!("fixtures/fixture.zip").as_slice(),
        include_bytes!("fixtures/headways.zip"),
        include_bytes!("fixtures/frequency_dwell.zip"),
        include_bytes!("fixtures/split.zip"),
        include_bytes!("fixtures/specific_change.zip"),
        include_bytes!("fixtures/dense.zip"),
        include_bytes!("fixtures/loop_frequencies.zip"),
    ] {
        let graph = build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("service.zip", feed)],
            &BuildOptions::default(),
        )
        .unwrap();
        let engine = Engine::new(graph).unwrap();
        for (board, change, wait) in [
            (0, 0, HalfHeadway),
            (0, 120, HalfHeadway),
            (61, 0, FullHeadway),
        ] {
            for end in [29_401, 30_600, 30_601, 31_201] {
                let mut q = route(end, true);
                q.allow_estimates = true;
                q.policy.board_slack_s = board;
                q.policy.transfer_slack_s = change;
                q.policy.frequency_wait = wait;
                let last = engine.route(&q).unwrap();
                q.arrive_by = false;
                let Some(trip) = last else {
                    q.at_s = end - 3600;
                    assert!(engine.route(&q).unwrap().is_none_or(|t| t.arrival_s > end));
                    continue;
                };
                assert!(trip.arrival_s <= end);
                q.at_s = trip.departure_s;
                let replay = engine.route(&q).unwrap().unwrap();
                assert_eq!(trip.journey, replay.journey);
                assert_eq!(trip.estimated, replay.estimated);
                q.at_s += 1;
                assert!(engine.route(&q).unwrap().is_none_or(|t| t.arrival_s > end));
                witnesses += 1;
            }
        }
    }
    assert!(witnesses >= 30);
}
