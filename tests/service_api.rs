//! Operational studies use the selected snapshot and must propagate failed sinks.
use viafold::{CancelToken, Engine, FleetRequest, SupplyRequest, kernel as k};

fn engine() -> Engine {
    Engine::new(
        k::build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("op.zip", include_bytes!("fixtures/fleet.zip"))],
            &Default::default(),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn the_default_stream_skips_runs_and_an_inactive_day_keeps_the_network_total() {
    let e = engine();
    let mut f: FleetRequest = serde_json::from_str(r#"{"date":20260715}"#).unwrap();
    let report = e.fleet(&f, |_| unreachable!()).unwrap();
    let total = report.rows.last().unwrap();
    assert_eq!((total.trips, total.vehicles, total.conflicts), (6, 4, 1));
    f.date = 20260718;
    let empty = e.fleet(&f, |_| unreachable!()).unwrap();
    assert_eq!(empty.rows.len(), 1);
    assert_eq!(empty.rows[0].trips, 0);
    let s: SupplyRequest = serde_json::from_str(r#"{"date":20260718}"#).unwrap();
    assert!(e.supply(&s).unwrap().rows.is_empty());
}

#[test]
fn an_error_or_cancellation_stops_the_stream() {
    let e = engine();
    let f: FleetRequest = serde_json::from_str(r#"{"date":20260715,"include_runs":true}"#).unwrap();
    let s: SupplyRequest = serde_json::from_str(r#"{"date":20260715}"#).unwrap();
    let mut count = 0;
    let msg = e
        .fleet(&f, |_| {
            count += 1;
            Err("closed".into())
        })
        .unwrap_err();
    assert_eq!((count, msg.as_str()), (1, "closed"));
    let cancel = CancelToken::new();
    assert!(
        e.fleet_with_cancel(&f, &cancel, |_| {
            count += 1;
            cancel.cancel();
            Ok(())
        })
        .unwrap_err()
        .contains("cancel")
    );
    assert_eq!(count, 2);
    assert!(
        e.supply_with_cancel(&s, &cancel)
            .unwrap_err()
            .contains("cancel")
    );
}

#[test]
fn route_scoping_and_bands_are_strict() {
    let e = engine();
    let f: FleetRequest = serde_json::from_str(
        r#"{"date":20260715,"route_filter":{"exclude":[{"feed":"op","route":"R2"}]}}"#,
    )
    .unwrap();
    assert_eq!(
        e.fleet(&f, |_| unreachable!())
            .unwrap()
            .rows
            .last()
            .unwrap()
            .trips,
        5
    );
    for by in ["route", "route_direction", "pattern"] {
        let q:SupplyRequest=serde_json::from_value(serde_json::json!({"date":20260715,"by":by,"bands":[[28800,29100]],"route_filter":{"include":[{"feed":"op","route":"R1"}]}})).unwrap();
        let band = &e.supply(&q).unwrap().rows[0];
        assert_eq!((band.trips, band.route), (1, "R1"));
        assert_eq!(band.pattern.is_some(), by == "pattern");
        assert_eq!(band.cycle_s.is_none(), by == "route");
    }
    let unknown: SupplyRequest = serde_json::from_str(
        r#"{"date":20260715,"route_filter":{"include":[{"feed":"op","route":"secret"}]}}"#,
    )
    .unwrap();
    assert!(!e.supply(&unknown).unwrap_err().contains("secret"));
    for body in [
        r#"{"date":20260715,"grid":{"start_s":0,"end_s":10,"step_s":1,"unexpected":1}}"#,
        r#"{"date":20260715,"layover_s":-1}"#,
    ] {
        assert!(serde_json::from_str::<FleetRequest>(body).is_err());
    }
    assert!(
        serde_json::from_str::<SupplyRequest>(r#"{"date":20260715,"bands":[[1,2,3]]}"#).is_err()
    );
}
