//! GTFS diagnostics should work before a street network exists.
use std::process::{Command, Output};

fn validate(path: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_viafold"))
        .args(["validate", path])
        .output()
        .unwrap()
}

#[test]
fn distinguishes_blocking_records_from_failed_input_and_redacts_values() {
    let bad = validate("tests/fixtures/invalid_records.zip");
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(json["high"], 70);
    assert_eq!(json["issues"].as_array().unwrap().len(), 64);
    assert_eq!(json["issues"][0]["priority"], "HIGH");
    assert_eq!(json["issues"][0]["line"], 6);
    assert_eq!(json["issues"][0]["field"], "stop_lat");
    assert_eq!(json["issues"][0]["kind"], "NumberParseError");
    assert!(!json.to_string().to_lowercase().contains("private"));
    assert!(!json.to_string().contains("invalid_records"));
    for file in ["tests/fixtures/grid.osm.pbf", "private-missing.zip"] {
        let unreadable = validate(file);
        assert_eq!(unreadable.status.code(), Some(1));
        assert!(unreadable.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&unreadable.stderr).contains(file));
    }
}

#[test]
fn clean_and_partial_schedules_can_be_inspected_without_streets() {
    for name in [
        "weekday",
        "night",
        "fixture",
        "sunday",
        "exact_frequency",
        "frequency_dwell",
        "dense_frequency",
        "headway_dwell",
        "station_minimum",
    ] {
        let checked = validate(&format!("tests/fixtures/{name}.zip"));
        assert!(
            checked.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&checked.stdout)
        );
        let report: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
        assert_eq!(report["high"], 0);
        let all: u64 = ["high", "medium", "low", "unknown"]
            .iter()
            .map(|&field| report[field].as_u64().unwrap())
            .sum();
        assert_eq!(report["issues"].as_array().unwrap().len(), all as usize);
    }
}

#[test]
fn linked_trips_need_trip_ids_and_consistent_optional_stops() {
    for good in ["through", "reboard", "split"] {
        let v = validate(&format!("tests/fixtures/{good}.zip"));
        assert!(v.status.success());
        let report: serde_json::Value = serde_json::from_slice(&v.stdout).unwrap();
        assert_eq!(report["high"], 0);
        assert_eq!(report["medium"], 0);
    }
    for bad in ["missing_trip", "duplicate_link", "wrong_endpoint"] {
        let v = validate(&format!("tests/fixtures/{bad}.zip"));
        assert_eq!(v.status.code(), Some(2));
        let report: serde_json::Value = serde_json::from_slice(&v.stdout).unwrap();
        assert_eq!(report["high"], 1);
        assert_eq!(report["issues"][0]["table"], "transfers");
        assert!(!report.to_string().contains("A:2"));
    }
}
