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
        "overtaking",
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

#[test]
fn the_bundled_stop_check_reports_coverage_offline() {
    let checked = validate("tests/fixtures/fixture.zip");
    assert!(checked.status.success());
    assert!(checked.stderr.is_empty());
    let report: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(
        report["population"],
        serde_json::json!({"checked": 3, "flagged": 0, "uncovered": 0})
    );
    assert_eq!(report["medium"], 0);
}

#[test]
fn separate_missing_density_from_sparse_stops_and_indoor_nodes() {
    let archive = include_bytes!("fixtures/population.zip");
    let summary = viafold::validate_gtfs(archive).unwrap();
    assert_eq!(
        summary.population,
        viafold::PopulationCoverage {
            checked: 5,
            flagged: 1,
            uncovered: 1
        }
    );
    assert_eq!(summary.medium, 1);
    assert_eq!(summary.high, 0);
    assert_eq!(summary.issues.len(), 1);
    let issue = &summary.issues[0];
    assert_eq!(issue.kind, "SuspectStopLocationError");
    assert_eq!(issue.line, 6);
    let json = serde_json::to_string(&summary).unwrap();
    for word in [
        "Sparse", "Unknown", "Indoor", "Offshore", "1.375", "-91.875",
    ] {
        assert!(!json.contains(word));
    }
}

#[test]
fn concurrent_inspections_keep_counts_local_to_each_archive() {
    let inputs = [
        (include_bytes!("fixtures/fixture.zip").as_slice(), (3, 0, 0)),
        (
            include_bytes!("fixtures/population.zip").as_slice(),
            (5, 1, 1),
        ),
        (
            include_bytes!("fixtures/invalid_records.zip").as_slice(),
            (4, 0, 0),
        ),
    ];
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for i in 0..8 {
            let start = &barrier;
            scope.spawn(move || {
                start.wait();
                for turn in 0..12 {
                    let (data, counts) = inputs[(i + turn) % inputs.len()];
                    let coverage = viafold::validate_gtfs(data).unwrap().population;
                    assert_eq!(
                        (coverage.checked, coverage.flagged, coverage.uncovered),
                        counts
                    );
                }
            });
        }
    });
}
