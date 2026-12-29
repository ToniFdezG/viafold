use super::*;
use serde_json::{Value, json};

const INLINE: u64 = 8 * 1024 * 1024;

fn one() -> Value {
    json!({
        "memory_bytes": INLINE,
        "graphs": [{"id":"a-2_B", "file":"old/file.viafold",
             "resident_bytes": 2048,"load_bytes": 300, "query_bytes": 500}]
    })
}

fn parse(data: &Value) -> Result<Plan, String> {
    Plan::parse(
        &serde_json::to_vec(data).unwrap(),
        Path::new("root"),
        11,
        &Config::parse(&[]).unwrap(),
    )
}

#[test]
fn validate_paths_and_totals_without_opening_a_network() {
    let mut setup = one();
    let floor = 11 + 2048 + 300 + 500;
    for limit in [floor - 1, floor, floor + 1] {
        setup["memory_bytes"] = json!(limit);
        let got = parse(&setup);
        assert_eq!(got.is_ok(), limit >= floor);
    }
    let plan = parse(&setup).unwrap();
    assert_eq!(plan.bytes, floor as u64 + 1 - 11);
    assert_eq!(plan.lookup["a-2_B"], Key(0));
    assert_eq!(plan.specs[0].file, Path::new("root/old/file.viafold"));
    for id in [
        "",
        "a, b",
        "a.b",
        "../a",
        "a/b",
        "a b",
        "a\\b",
        "é",
        &"x".repeat(65),
    ] {
        setup["graphs"][0]["id"] = json!(id);
        assert!(parse(&setup).is_err());
    }
    setup["graphs"][0]["id"] = json!("x".repeat(64));
    let first = setup["graphs"][0].clone();
    assert!(parse(&setup).is_ok());
    setup["graphs"] = json!([first, first]);
    assert!(parse(&setup).is_err());
    setup["graphs"][1]["id"] = json!("X".repeat(64));
    assert!(parse(&setup).is_ok());
}

#[test]
fn malformed_plans_never_disclose_operator_input() {
    let mut setup = one();
    for invalid in [
        json!({"graphs":[],"memory_bytes":INLINE}),
        json!(null),
        json!([]),
    ] {
        assert!(parse(&invalid).is_err());
    }
    for (field, value) in [
        ("extra", json!(true)),
        ("file", json!("")),
        ("file", json!("https://example.invalid/hidden")),
        ("file", json!("bad\u{0}path")),
        ("resident_bytes", json!(0)),
        ("load_bytes", json!(0)),
        ("query_bytes", json!(0)),
        ("query_bytes", json!(-1)),
        ("resident_bytes", json!(u64::MAX)),
        ("load_bytes", json!(u64::MAX)),
        ("query_bytes", json!(u64::MAX)),
    ] {
        let mut bad = setup.clone();
        bad["graphs"][0][field] = value;
        assert!(parse(&bad).is_err(), "{field}");
    }
    setup["hidden"] = json!("private");
    let err = parse(&setup).err().unwrap();
    assert!(!err.contains("hidden") && !err.contains("private"));
    assert!(
        Plan::parse(
            br#"{"graphs":[],"graphs":[]}"#,
            Path::new("."),
            0,
            &Config::parse(&[]).unwrap()
        )
        .is_err()
    );
    setup = one();
    setup["graphs"] = Value::Array(vec![setup["graphs"][0].clone(); MAX_GRAPHS + 1]);
    assert!(parse(&setup).is_err());
    assert!(
        Plan::parse(
            &vec![b' '; MAX_PLAN_BYTES + 1],
            Path::new("."),
            0,
            &Config::parse(&[]).unwrap()
        )
        .is_err()
    );
    assert!(Plan::read(Path::new("."), 0, &Config::parse(&[]).unwrap()).is_err());
}

#[test]
fn validate_the_whole_snapshot_set_per_graph() {
    let mut setup = one();
    let item = json!({"feed":"a","date":20260715,"file":"snap.pb"});
    setup["graphs"][0]["updates"] = json!([item]);
    setup["graphs"][0]["max_age_s"] = json!(500);
    assert!(parse(&setup).is_ok());
    for (field, bad) in [
        ("feed", json!("")),
        ("date", json!(20260230)),
        ("file", json!("")),
        ("file", json!("http://example.invalid/path")),
        ("other", json!(true)),
    ] {
        let mut invalid = setup.clone();
        invalid["graphs"][0]["updates"][0][field] = bad;
        assert!(parse(&invalid).is_err());
    }
    setup["graphs"][0]["updates"] = json!([item, item]);
    assert!(parse(&setup).is_err());
    setup["graphs"][0]["updates"][1]["date"] = json!(20260716);
    assert!(parse(&setup).is_ok());
    setup["graphs"][0]["updates"] = json!([]);
    // A saved graph may already carry snapshots. Check freshness on load.
    assert!(parse(&setup).is_ok());
}

#[test]
fn accept_explicit_graph_admission_and_reject_invalid_limits() {
    let mut setup = one();
    let limit = |workers, max_queued| json!({"workers":workers, "max_queued":max_queued});
    setup["graphs"][0]["admission"] = limit(1, 0);
    assert!(parse(&setup).is_ok());
    for bad in [
        limit(0, 0),
        limit(2, 0),
        limit(1, 1),
        limit(-1, 0),
        limit(1, -1),
        json!({"workers":1}),
        json!({"max_queued":0}),
        json!({"workers":1,"max_queued":0,"other":true}),
    ] {
        setup["graphs"][0]["admission"] = bad;
        assert!(parse(&setup).is_err());
    }
}

#[test]
fn explicit_limits_are_objects_and_use_the_configured_queue_capacity() {
    let mut setup = one();
    let config = Config::parse(&[
        "--workers".into(),
        "4".into(),
        "--queue-timeout-ms".into(),
        "100".into(),
        "--max-queued".into(),
        "3".into(),
    ])
    .unwrap();
    for (value, accepted) in [
        (json!({"workers":4,"max_queued":3}), true),
        (json!({"workers":4,"max_queued":4}), false),
        (json!({"workers":5,"max_queued":3}), false),
        (json!({"workers":1,"max_queued":0}), true),
        (json!(null), false),
        (json!([1, 0]), false),
    ] {
        setup["graphs"][0]["admission"] = value.clone();
        let data = serde_json::to_vec(&setup).unwrap();
        assert_eq!(
            Plan::parse(&data, Path::new("root"), 11, &config).is_ok(),
            accepted,
            "{value}"
        );
    }
}
