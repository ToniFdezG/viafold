use super::*;
use crate::{CancelToken, JourneyMatrixRequest, MatrixRequest};
use std::sync::Barrier;

fn engine(extra: usize) -> Engine {
    let source = crate::kernel::build_from_bytes(
        include_bytes!("../fixtures/grid.osm.pbf"),
        &[("city.zip", include_bytes!("../fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap();
    Engine::new(source).unwrap().with_max_extra_threads(extra)
}

fn matrix() -> MatrixRequest {
    serde_json::from_value(serde_json::json!({
        "date": 20260715, "departures_s": [28500, 28800, 28500],
        "origins": [[-77.05,38.9],[-77.04,38.905],[-77.05,38.9]],
        "destinations": [[-77.04,38.905],[-77.03,38.91]],
        "limits": {"walk_minutes":5,"trip_minutes":60,"rides":2,"threads":8}
    }))
    .unwrap()
}

fn journeys() -> JourneyMatrixRequest {
    serde_json::from_value(serde_json::json!({
        "date": 20260715,"at_s":[30600,30601,30600],"arrive_by":true,
        "origins":[[-77.05,38.9],[-77.04,38.905]],
        "destinations":[[-77.04,38.905],[-77.03,38.91]],
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"threads":8}
    }))
    .unwrap()
}

#[test]
fn no_threads_are_reserved_for_an_invalid_query() {
    let graph = engine(2);
    let mut m = matrix();
    for invalid in [0, 9] {
        m.limits.threads = invalid;
        let error = graph.matrix(&m, |_| Ok(())).unwrap_err();
        assert!(error.contains("threads"));
        assert_eq!(graph.parallelism.reserve(8).count(), 3);
    }
}

#[test]
fn concurrent_requests_and_snapshots_share_the_same_extras() {
    let graph = engine(5);
    let next = graph
        .with_realtime(
            "city",
            20260715,
            include_bytes!("../fixtures/delayed.pb"),
            None,
        )
        .unwrap();
    let ready = Barrier::new(8);
    let total = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for i in 0..8 {
            let g = if i % 2 == 0 { &graph } else { &next };
            let ready = &ready;
            let mut request = journeys();
            request.limits.threads = 3;
            jobs.push(scope.spawn(move || {
                let query = request.prepare(g, &CancelToken::new());
                // Hold all eight reservations until the last one arrives.
                ready.wait();
                query.unwrap().params.n_threads
            }));
        }
        jobs.into_iter().map(|j| j.join().unwrap()).sum::<usize>()
    });
    assert_eq!(total, 8 + 5);
    assert_eq!(next.parallelism.reserve(8).count(), 6);
}

#[test]
fn exhaustion_changes_parallelism_only_and_unwinding_returns_capacity() {
    let graph = engine(3);
    let m = matrix();
    let run = || {
        let mut result = Vec::new();
        graph
            .matrix(&m, |r| {
                result.extend_from_slice(r.minutes);
                Ok(())
            })
            .unwrap();
        result
    };
    let expected = run();
    let borrowed = graph.parallelism.reserve(8);
    assert_eq!(borrowed.count(), 4);
    let prepared = graph.prepare(&m, m.destinations.len()).unwrap();
    assert_eq!(prepared.params.transit.n_threads, 1);
    assert_eq!(prepared.params.street.n_threads, 1);
    drop(prepared);
    assert_eq!(run(), expected);
    drop(borrowed);
    assert!(graph.matrix(&m, |_| Err("closed".into())).is_err());
    assert_eq!(graph.parallelism.reserve(8).count(), 4);
    let cancel = CancelToken::new();
    assert!(
        graph
            .matrix_with_cancel(&m, &cancel, |_| {
                cancel.cancel();
                Ok(())
            })
            .is_err()
    );
    assert_eq!(graph.parallelism.reserve(8).count(), 4);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = graph.matrix(&m, |_| panic!("sink failure"));
    }));
    assert!(panic.is_err());
    assert_eq!(graph.parallelism.reserve(8).count(), 4);
    assert_eq!(run(), expected);
}

#[test]
fn zero_extras_keep_work_on_the_caller() {
    let graph = engine(0);
    let matrix = matrix();
    let prepared = graph.prepare(&matrix, matrix.destinations.len()).unwrap();
    assert_eq!(prepared.params.transit.n_threads, 1);
    assert_eq!(prepared.params.street.n_threads, 1);
    let journey = journeys().prepare(&graph, &CancelToken::new()).unwrap();
    assert_eq!(journey.params.n_threads, 1);
}

#[test]
fn overlapping_streams_match_serial_calls_when_capacity_is_tight() {
    fn collect(engine: &Engine, q: &MatrixRequest) -> Vec<u8> {
        let mut bytes = Vec::new();
        engine
            .matrix(q, |row| {
                serde_json::to_writer(&mut bytes, &row).unwrap();
                bytes.push(b'\n');
                Ok(())
            })
            .unwrap();
        bytes
    }

    let graph = engine(2);
    let mut m = matrix();
    m.cell_budget = m.destinations.len() * 2;
    let mut one = matrix();
    one.limits.threads = 1;
    let expected = collect(&graph, &one);
    let ready = Barrier::new(16);
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                ready.wait();
                for _ in 0..4 {
                    assert_eq!(collect(&graph, &m), expected);
                }
            });
        }
    });
    assert_eq!(graph.parallelism.reserve(8).count(), 3);
}
