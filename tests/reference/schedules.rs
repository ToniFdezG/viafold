//! Public matrix and cutoff checks against all boardable vehicles.
use super::network;
use viafold::kernel::{self, CallChange, CallUpdate, Prediction, TripUpdate};
use viafold::{AccessibilityRequest, Decay, Engine, JourneyCell, MatrixRequest};

const DAY: u32 = 20260715;
const A: [f64; 2] = [-77.05, 38.9];
const X: [f64; 2] = [-77.04, 38.905];
const B: [f64; 2] = [-77.03, 38.91];
const PASS: &[u8] = include_bytes!("../fixtures/overtaking.zip");
const RUNS: [[u32; 3]; 2] = [[28800, 29400, 30600], [29100, 29520, 30000]];
const STARTS: [u32; 9] = [
    28500, 28737, 28738, 28739, 29037, 29038, 29039, 29100, 28500,
];

fn request() -> MatrixRequest {
    serde_json::from_value(serde_json::json!({
      "date":DAY, "departures_s":STARTS, "origins":[A], "destinations":[X,B],
      "limits":{"walk_minutes":5,"trip_minutes":60,"rides":1}
    }))
    .unwrap()
}

// A one-second access walk, 60 seconds of margin and a strictly later
// departure. The last walk adds one second on this fixture.
fn arrivals(runs: &[[u32; 3]], start: u32) -> [Option<u32>; 2] {
    [1, 2].map(|i| {
        runs.iter()
            .filter(|r| r[0] > start + 61)
            .map(|r| r[i] + 1)
            .min()
    })
}

fn check(engine: &Engine, runs: &[[u32; 3]]) {
    let query = request();
    let mut samples = 0;
    engine
        .matrix(&query, |row| {
            let start = STARTS[samples];
            assert_eq!(row.departure_s, start);
            let expected = arrivals(runs, start).map(|t| t.map(|end| (end - start) / 60));
            assert_eq!(row.minutes, expected, "departure {start}");
            samples += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(samples, STARTS.len());
    let scores = AccessibilityRequest {
        query,
        opportunities: vec![vec![1., 0.], vec![0., 1.]],
        cutoffs: vec![15, 16, 24, 25, 26, 28, 30, 35, 36],
        decay: Decay::default(),
    };
    let mut checked = 0;
    engine
        .accessibility(&scores, |row| {
            let start = STARTS[row.sample];
            let end = arrivals(runs, start)[row.opportunity];
            let expected: Vec<_> = row
                .cutoffs
                .iter()
                .map(|&m| f64::from(end.is_some_and(|t| t - start < (m as u32) * 60)))
                .collect();
            assert_eq!(
                row.values,
                Some(expected.as_slice()),
                "at {start}, column {}",
                row.opportunity
            );
            checked += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(checked, 2 * STARTS.len());
}

#[test]
fn the_earliest_vehicle_can_change_between_two_destinations() {
    let graph = network(PASS);
    let restored = kernel::Network::from_bytes(&graph.to_bytes()).unwrap();
    for net in [graph, restored] {
        let engine = Engine::new(net).unwrap();
        check(&engine, &RUNS);
        let q = serde_json::from_value(serde_json::json!({
          "date":DAY, "at_s":STARTS, "origins":[A], "destinations":[X,B],
          "limits":{"walk_minutes":5,"trip_minutes":60,"rides":1}
        }))
        .unwrap();
        let mut rows = 0;
        engine
            .journey_matrix(&q, |r| {
                let expected = arrivals(&RUNS, STARTS[r.sample]);
                for (cell, time) in r.cells.iter().zip(expected) {
                    let arrival = match cell {
                        JourneyCell::Found {
                            arrival_s,
                            estimated: false,
                            boardings: 1,
                            ..
                        } => Some(*arrival_s),
                        JourneyCell::Unreachable => None,
                        other => panic!("unexpected journey {other:?}"),
                    };
                    assert_eq!(arrival, time);
                }
                rows += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(rows, STARTS.len());
    }
}

#[test]
fn cancelled_and_delayed_vehicles_only_affect_the_updated_layer() {
    let base = Engine::new(network(PASS)).unwrap();
    check(&base, &RUNS);
    let changed = |update| {
        Engine::new(kernel::apply_trip_updates(base.network(), "feed", DAY, &[update]).unwrap())
            .unwrap()
    };
    let cancel = changed(TripUpdate {
        trip: "T2".into(),
        cancelled: true,
        ..Default::default()
    });
    check(&cancel, &RUNS[..1]);
    let delay = changed(TripUpdate {
        trip: "T2".into(),
        calls: vec![CallUpdate {
            sequence: Some(3),
            stop: Some("B".into()),
            change: CallChange::Predict {
                arrival: Some(Prediction::Delay(720)),
                departure: None,
            },
        }],
        ..Default::default()
    });
    let mut revised = RUNS;
    revised[1][2] += 720;
    check(&delay, &revised);
    check(&base, &RUNS);
}

#[test]
fn cancelling_one_reader_keeps_the_other_chunks_intact() {
    let engine = Engine::new(network(PASS)).unwrap();
    let start = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for (threads, budget, stop) in [(1, 2, true), (2, 4, false), (3, 10, true), (4, 10, false)]
        {
            let engine = &engine;
            let start = &start;
            scope.spawn(move || {
                let mut q = request();
                q.origins.resize(5, q.origins[0]);
                q.limits.threads = threads;
                q.cell_budget = budget;
                let cancel = viafold::CancelToken::new();
                let mut rows = 0;
                start.wait();
                let result = engine.matrix_with_cancel(&q, &cancel, |row| {
                    let clock = STARTS[rows / 5];
                    let expected = arrivals(&RUNS, clock).map(|t| t.map(|end| (end - clock) / 60));
                    assert_eq!((row.sample, row.origin), (rows / 5, rows % 5));
                    assert_eq!(row.minutes, expected);
                    rows += 1;
                    if stop && rows == 7 {
                        cancel.cancel();
                    }
                    Ok(())
                });
                if stop {
                    assert_eq!(
                        result.unwrap_err(),
                        kernel::RouteError::Cancelled.to_string()
                    );
                    assert_eq!(rows, 7);
                } else {
                    result.unwrap();
                    assert_eq!(rows, STARTS.len() * 5);
                }
            });
        }
    });
    check(&engine, &RUNS);
}
