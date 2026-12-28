//! GTFS offsets remain elapsed seconds even when the local clock jumps.
use serde_json::{Value, json};
use viafold::kernel::build_from_bytes;
use viafold::{CancelToken, ClockInput, ClockRequest, Engine};

fn new_york() -> Engine {
    let graph = build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("city.zip", include_bytes!("fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap();
    Engine::new(graph).unwrap()
}

fn run(net: &Engine, date: u32, values: Value) -> Result<Value, String> {
    let q = serde_json::from_value(json!({"date":date,"times":values})).unwrap();
    net.clock(&q)
        .map(|result| serde_json::to_value(result).unwrap())
}

#[test]
fn one_origin_serves_local_offset_utc_and_epoch_inputs() {
    let net = new_york();
    let result = run(
        &net,
        20260715,
        json!([
            {"local":"2026-07-15T07:55:00"}, {"at_s":30601},
            {"instant":"2026-07-15T12:30:01Z"}, {"unix_s":1784118601},
            {"instant":"2026-07-15T18:15:01+05:45"}, {"at_s":30601},
            {"local":"2026-07-16T00:05:00"}
        ]),
    )
    .unwrap();
    assert_eq!(result["date"], 20260715);
    assert_eq!(result["origin_unix_s"], 1784088000);
    assert_eq!(result["agency_timezone"], "America/New_York");
    assert_eq!(result["times"][0]["at_s"], 28500);
    for i in 1..6 {
        assert_eq!(
            result["times"][i],
            json!({
                "at_s":30601,"unix_s":1784118601,
                "utc":"2026-07-15T12:30:01Z","local":"2026-07-15T08:30:01-04:00"
            })
        );
    }
    assert_eq!(result["times"][6]["at_s"], 86700);
}

#[test]
fn spring_skips_an_hour_of_labels_but_no_elapsed_seconds() {
    let net = new_york();
    let result = run(
        &net,
        20260308,
        json!([
            {"at_s":0},{"local":"2026-03-08T01:59:59"},{"local":"2026-03-08T03:00:00"},
            {"at_s":43200},{"at_s":172799}
        ]),
    )
    .unwrap();
    assert_eq!(result["origin_unix_s"], 1772942400);
    let times = &result["times"];
    assert_eq!(times[0]["local"], "2026-03-07T23:00:00-05:00");
    assert_eq!(times[1]["at_s"], 10799);
    assert_eq!(times[2]["at_s"], 10800);
    assert_eq!(times[3]["local"], "2026-03-08T12:00:00-04:00");
    assert_eq!(times[4]["local"], "2026-03-09T23:59:59-04:00");
    let e = run(
        &net,
        20260308,
        json!([{"at_s":0},{"local":"2026-03-08T02:30:00"}]),
    )
    .unwrap_err();
    assert!(e.contains("times[1]") && e.contains("does not exist"));
    assert!(!e.contains("02:30:00"));
}

#[test]
fn autumn_requires_an_offset_for_both_occurrences_of_the_same_local_label() {
    let net = new_york();
    let result = run(
        &net,
        20261101,
        json!([
            {"instant":"2026-11-01T01:30:00-04:00"},
            {"instant":"2026-11-01T01:30:00-05:00"},
            {"at_s":43200}
        ]),
    )
    .unwrap();
    assert_eq!(result["origin_unix_s"], 1793509200);
    let times = &result["times"];
    assert_eq!(times[0]["at_s"], 1800);
    assert_eq!(times[1]["at_s"], 5400);
    assert_eq!(times[0]["local"], "2026-11-01T01:30:00-04:00");
    assert_eq!(times[1]["local"], "2026-11-01T01:30:00-05:00");
    assert_eq!(times[2]["local"], "2026-11-01T12:00:00-05:00");
    let e = run(&net, 20261101, json!([{"local":"2026-11-01T01:30:00"}])).unwrap_err();
    assert!(e.contains("ambiguous") && e.contains("instant"));
    assert!(run(&net, 20261101, json!([{"local":"2026-11-01T00:30:00"}])).is_err());
    let previous = run(&net, 20261031, json!([{"local":"2026-11-01T00:30:00"}])).unwrap();
    assert_eq!(previous["times"][0]["at_s"], 88200);
}

#[test]
fn invalid_inputs_never_round_shift_or_require_active_service() {
    let net = new_york();
    // A calendar outside the feed's coverage can still be converted.
    assert!(run(&net, 20360229, json!([{"at_s":1}])).is_ok());
    for date in [0, 101, 20250229, 20261301, 100000101] {
        assert!(run(&net, date, json!([{"at_s":1}])).is_err());
    }
    for value in [
        json!({"at_s":172800}),
        json!({"unix_s":i64::MAX}),
        json!({"unix_s":i64::MIN}),
        json!({"unix_s":1784087999}),
        json!({"unix_s":1784260800}),
        json!({"local":"2026-07-15T07:55:00Z"}),
        json!({"local":"2026-07-15T24:00:00"}),
        json!({"local":"2026-07-15T07:55:60"}),
        json!({"local":"2026-07-15T7:55:00"}),
        json!({"instant":"2026-07-15T07:55:00"}),
        json!({"instant":"2026-07-15T07:55:00.1Z"}),
        json!({"instant":"2026-07-15T07:55:00.0000000001Z"}),
        json!({"instant":"2026-07-15T12:59:60Z"}),
        json!({"instant":"2026-07-15T12:00:00-24:00"}),
        json!({"instant":"2026-07-15T12:00:00+5:30"}),
        json!({"instant":"2026-07-15T12:00:00+03 45"}),
        json!({"instant":"2026-07-15T12:00:éZ"}),
    ] {
        assert!(run(&net, 20260715, json!([value])).is_err(), "{value}");
    }
    for times in [
        json!([{"at_s":0,"local":"x"}]),
        json!([{"at_s":1.5}]),
        json!([{"now":true}]),
    ] {
        assert!(
            serde_json::from_value::<ClockRequest>(json!({"date":20260715,"times":times})).is_err()
        );
    }
}

#[test]
fn check_size_cancellation_and_missing_agency_before_returning_any_values() {
    let net = new_york();
    let mut q = ClockRequest {
        date: 20260715,
        times: Vec::new(),
    };
    assert!(net.clock(&q).is_err());
    q.times = vec![ClockInput::AtS(0); 4096];
    let token = CancelToken::new();
    token.cancel();
    assert!(net.clock_with_cancel(&q, &token).is_err());
    assert_eq!(net.clock(&q).unwrap().times.len(), 4096);
    q.times.push(ClockInput::AtS(1));
    assert!(net.clock(&q).is_err());
    q.times.truncate(1);
    let roads = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[],
            &Default::default(),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(roads.clock(&q).unwrap_err().contains("transit"));
}
