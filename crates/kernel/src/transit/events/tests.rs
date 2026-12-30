//! Storage invariants, both clock layouts and isolation across updates.
use super::*;
use crate::{
    apply_trip_updates, build_from_bytes, CallChange, CallUpdate, Network, Prediction, TripUpdate,
};

#[test]
fn exact_storage_including_one_second_dwell_and_signed_clocks() {
    let edges = [i32::MIN, -172801, -1, 0, 1, 86400, 172801, i32::MAX - 1];
    for n in 1..=edges.len() {
        let arrivals = edges[..n].to_vec();
        for mask in 0..(1 << n) {
            let departures: Vec<_> = arrivals
                .iter()
                .enumerate()
                .map(|(i, &t)| t + ((mask >> i) & 1))
                .collect();
            let mut times = EventTimes::new(arrivals.clone(), departures.clone());
            assert_eq!(times.arrivals(), arrivals);
            assert_eq!(times.departures(), departures);
            assert_eq!(times.values.len(), if mask == 0 { n } else { 2 * n });
            let copy = times.clone();
            for i in 0..n {
                times.set(i, 7, 7);
            }
            assert_eq!(times.arrivals(), vec![7; n]);
            let flat = EventTimes::new(vec![7; n], vec![7; n]);
            assert_eq!(times, flat);
            assert_eq!(copy.arrivals(), arrivals);
            assert_eq!(copy.departures(), departures);
        }
    }
}

fn network(file: &[u8]) -> Network {
    build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[("line.zip", file)],
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn graph_roundtrip_keeps_one_column_or_both_including_negative_offsets() {
    for (file, shared) in [
        (
            include_bytes!("../../../../../tests/fixtures/fixture.zip").as_slice(),
            true,
        ),
        (
            include_bytes!("../../../../../tests/fixtures/headway_dwell.zip").as_slice(),
            false,
        ),
    ] {
        let original = network(file);
        let graph = original.to_bytes();
        let reloaded = Network::from_bytes(&graph).unwrap();
        assert_eq!(reloaded.to_bytes(), graph);
        for g in [&original, &reloaded] {
            let t = &g.layer().patterns[0].trips[0];
            assert_eq!(t.times.departure_at == 0, shared);
            if shared {
                assert!(std::ptr::eq(t.arrivals(), t.departures()));
            } else {
                assert_eq!(t.arrivals(), [-120, 600]);
                assert_eq!(t.departures(), [0, 600]);
            }
        }
    }
}

#[test]
fn a_prediction_can_separate_one_call_without_changing_the_base_date() {
    let base = network(include_bytes!("../../../../../tests/fixtures/fixture.zip"));
    let original = base.to_bytes();
    let change = TripUpdate {
        trip: "T1".into(),
        delay_s: Some(5),
        calls: vec![CallUpdate {
            sequence: Some(2),
            stop: None,
            change: CallChange::Predict {
                arrival: Some(Prediction::Delay(5)),
                departure: Some(Prediction::Delay(6)),
            },
        }],
        ..Default::default()
    };
    let updated = apply_trip_updates(&base, "line", 20260715, &[change]).unwrap();
    let times = |g: &Network, date| {
        g.layer()
            .vehicle("line", "T1", date)
            .unwrap()
            .unwrap()
            .calls(false)
            .map(|call| (call.arrival_s, call.departure_s))
            .collect::<Vec<_>>()
    };
    assert_eq!(times(&updated, 20260715), [(28805, 28805), (29405, 29406)]);
    assert_eq!(times(&updated, 20260716), [(28800, 28800), (29400, 29400)]);
    assert_eq!(times(&base, 20260715), [(28800, 28800), (29400, 29400)]);
    assert_eq!(base.to_bytes(), original);
}
