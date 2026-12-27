//! Boundary cases on a generated street grid and a public two-ride GTFS.
#[path = "support/vigo.rs"]
mod vigo;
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
        origin: point(A),
        destination: point(B),
        date: DAY,
        at_s,
        arrive_by,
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
    let (board, alight) = vigo::reference(false, START).unwrap();
    // Peabiru accounts for a one-second connector on each side, even at
    // these stops. Its scheduled boarding test is strictly later than +60s.
    let latest = board - 61 - 1;
    let arrival = alight + 1;
    assert_eq!(vigo::reference(true, alight), Some((board, alight)));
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
        origin: point(A),
        destination: point(X),
        date: q.date,
        at_s: q.departures_s[0],
        limits: limits(),
        arrive_by: false,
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
