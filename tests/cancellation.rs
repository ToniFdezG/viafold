//! Cancellation belongs to a single request. Partial streams are errors.
use serde_json::json;
use std::time::{Duration, Instant};
use viafold::kernel::{BuildOptions, RouteError, build_from_bytes};
use viafold::{
    AccessibilityRequest, CancelToken, Engine, MatrixRequest, ReachRequest, RouteRequest,
    TravelMode, ViaRequest,
};

fn graph() -> Engine {
    Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("line.zip", include_bytes!("fixtures/fixture.zip"))],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap()
}

fn cancelled<T>(result: Result<T, String>) {
    assert!(matches!(result, Err(message) if message.contains("cancelled")));
}

fn request() -> serde_json::Value {
    json!({"date":20260715,"at_s":30601,"arrive_by":true,
       "origin":[-77.05,38.9],"destination":[-77.03,38.91],
       "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}})
}

#[test]
fn expired_and_manual_tokens_are_shared_only_with_their_clones() {
    let engine = graph();
    let route: RouteRequest = serde_json::from_value(request()).unwrap();
    let reach: ReachRequest = serde_json::from_value(json!({
        "mode": "transit",
        "origin": [-77.05, 38.9],
        "date": 20260715,
        "at_s": 28500,
        "cutoffs": [5, 20, 40],
        "zoom": 12
    }))
    .unwrap();
    let via: ViaRequest = serde_json::from_value(json!({
        "query": request(),
        "visits": [{
            "point": [-77.04, 38.905],
            "stay_s": 210,
            "start_from_s": 29410,
            "start_by_s": 29420
        }]
    }))
    .unwrap();
    let token = CancelToken::with_deadline(Instant::now() + Duration::from_secs(60));
    let clone = token.clone();
    assert!(clone.check().is_ok());
    std::thread::spawn(move || token.cancel()).join().unwrap();
    for token in [clone, CancelToken::with_deadline(Instant::now())] {
        assert_eq!(token.check(), Err(RouteError::Cancelled));
        cancelled(engine.route_with_cancel(&route, &token));
        cancelled(engine.plan_with_cancel(&route, 4, &token));
        cancelled(engine.via_with_cancel(&via, &token));
        cancelled(engine.reach_with_cancel(&reach, &token));
    }
    let fresh = CancelToken::new();
    assert_eq!(
        engine
            .route_with_cancel(&route, &fresh)
            .unwrap()
            .unwrap()
            .departure_s,
        28738
    );
    assert!(engine.via_with_cancel(&via, &fresh).unwrap().is_some());
    engine.reach_with_cancel(&reach, &fresh).unwrap();
}

#[test]
fn stop_streams_after_one_row_even_when_the_entire_chunk_was_ready() {
    let engine = graph();
    for mode in [TravelMode::Walk, TravelMode::Transit] {
        let mut matrix: MatrixRequest = serde_json::from_value(json!({
            "date":20260715,"departures_s":[28500],"origins":[[-77.05,38.9],[-77.04,38.905]],
            "destinations":[[-77.04,38.905],[-77.03,38.91]],"limits":{"threads":2}
        }))
        .unwrap();
        matrix.mode = mode;
        let token = CancelToken::new();
        let mut seen = 0;
        cancelled(engine.matrix_with_cancel(&matrix, &token, |_| {
            seen += 1;
            token.cancel();
            Ok(())
        }));
        assert_eq!(seen, 1);
        cancelled(
            engine.matrix_with_cancel(&matrix, &token, |_| panic!("cancelled before assembly")),
        );
        let scores = AccessibilityRequest {
            query: matrix,
            opportunities: vec![vec![3., 5.], vec![0., 1.]],
            cutoffs: vec![15, 35],
            decay: Default::default(),
        };
        let token = CancelToken::new();
        let mut count = 0;
        cancelled(engine.accessibility_with_cancel(&scores, &token, |_| {
            count += 1;
            token.cancel();
            Ok(())
        }));
        assert_eq!(count, 1);
        let mut complete = 0;
        engine
            .accessibility(&scores, |_| {
                complete += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(complete, 4);
    }
}
