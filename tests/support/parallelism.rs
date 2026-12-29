use super::*;
use crate::{CancelToken, JourneyMatrixRequest, MatrixRequest};
use std::sync::Barrier;

fn engine(callers: usize, total: usize) -> Engine {
    let source = crate::kernel::build_from_bytes(
        include_bytes!("../fixtures/grid.osm.pbf"),
        &[("city.zip", include_bytes!("../fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap();
    Engine::new(source)
        .unwrap()
        .with_routing_threads(callers, total)
        .unwrap()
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
    let graph = engine(1, 3);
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
    let graph = engine(8, 13);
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
    let spare = [8; 8].map(|n| next.parallelism.reserve(n));
    assert_eq!(spare.iter().map(Workers::count).sum::<usize>(), 13);
}

#[test]
fn exhaustion_changes_parallelism_only_and_unwinding_returns_capacity() {
    let graph = engine(1, 4);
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
    let prepared = graph
        .prepare(&m, m.destinations.len(), &CancelToken::new())
        .unwrap();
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
    let graph = engine(4, 4);
    let matrix = matrix();
    let prepared = graph
        .prepare(&matrix, matrix.destinations.len(), &CancelToken::new())
        .unwrap();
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

    let graph = engine(16, 18);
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
    assert_eq!(graph.parallelism.reserve(8).count(), 2);
}

#[test]
fn the_first_large_matrix_leaves_capacity_for_other_callers() {
    let graph = engine(4, 10);
    let pool = &graph.parallelism;
    let active = [8, 8, 8, 8].map(|n| pool.reserve(n));
    assert_eq!(active.each_ref().map(Workers::count), [3, 3, 2, 2]);
    // Embedded applications can exceed their declared admission. The
    // extra caller still cannot reserve more than the shared allowance.
    assert_eq!(pool.reserve(8).count(), 1);
    drop(active);
    let active = [2, 8, 8, 8].map(|n| pool.reserve(n));
    assert_eq!(active.each_ref().map(Workers::count), [2, 3, 3, 2]);
}

#[test]
fn the_declared_callers_fit_in_the_total() {
    assert!(engine(1, 1).with_routing_threads(0, 0).is_err());
    assert!(engine(1, 1).with_routing_threads(0, 8).is_err());
    assert!(engine(1, 1).with_routing_threads(2, 1).is_err());
    let graph = engine(1, usize::MAX);
    assert_eq!(graph.parallelism.reserve(8).count(), 8);
}

#[test]
fn reservations_stay_balanced_when_jobs_finish_in_a_different_order() {
    let graph = engine(4, 10);
    let pool = &graph.parallelism;
    let mut jobs = [8; 4].map(|n| pool.reserve(n));
    for next in [1, 3, 0, 2, 2, 0, 1, 3] {
        let released = jobs[next].count();
        jobs[next] = pool.reserve(1);
        jobs[next] = pool.reserve(8);
        assert_eq!(jobs[next].count(), released);
        assert_eq!(jobs.iter().map(Workers::count).sum::<usize>(), 10);
    }
}

#[test]
fn a_smaller_thread_grant_cannot_bypass_the_stop_clock_limit() {
    let feed = &include_bytes!("../fixtures/loop_frequencies.zip")[..];
    let ids = (0..12)
        .map(|id| format!("feed-{id}.zip"))
        .collect::<Vec<_>>();
    let feeds = ids
        .iter()
        .map(|name| (name.as_str(), feed))
        .collect::<Vec<_>>();
    let source = crate::kernel::build_from_bytes(
        include_bytes!("../fixtures/grid.osm.pbf"),
        &feeds,
        &Default::default(),
    )
    .unwrap();
    let graph = Engine::new(source)
        .unwrap()
        .with_routing_threads(4, 4)
        .unwrap();
    let mut q = matrix();
    q.origins.resize(8, q.origins[0]);
    q.sampling.window_minutes = 180;
    q.sampling.draws_per_minute = 60;
    let columns = q.destinations.len();
    let error = graph
        .prepare(&q, columns, &CancelToken::new())
        .err()
        .unwrap();
    assert!(error.contains("64 MiB"), "{error}");
    q.limits.threads = 1;
    assert!(graph.prepare(&q, columns, &CancelToken::new()).is_ok());
}
