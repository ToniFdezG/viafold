//! The default graph build reuses validated records. The explicit direct
//! loader parses each table independently, which provides a second check.
use std::path::Path;
use viafold::kernel::{BuildOptions, build_from_bytes};

const GRID: &[u8] = include_bytes!("fixtures/grid.osm.pbf");

#[test]
fn the_two_readers_compile_identical_graphs_on_valid_feeds() {
    let mut direct = BuildOptions::default();
    direct.ignore_gtfs_errors = true;
    for name in [
        "ordered",
        "shuffled",
        "fixture",
        "overtaking",
        "evidence",
        "headways",
        "loop_frequencies",
        "frequency_dwell",
        "exact_frequency",
        "reboard",
        "through",
        "through_night",
        "through_frequency",
        "split",
        "indoor",
        "pathways",
        "station_minimum",
        "specific_change",
        "night",
        "pass_through",
        "cross_calendar",
        "vehicle_rules",
    ] {
        let bytes = std::fs::read(format!("tests/fixtures/{name}.zip")).unwrap();
        let data = &[("input.zip", &bytes[..])];
        let checked = build_from_bytes(GRID, data, &BuildOptions::default()).unwrap();
        let independent = build_from_bytes(GRID, data, &direct).unwrap();
        assert_eq!(checked.to_bytes(), independent.to_bytes(), "{name}");
    }
}

#[test]
fn validation_refuses_every_invalid_archive_in_input_order() {
    let first = include_bytes!("fixtures/invalid_records.zip");
    let second = include_bytes!("fixtures/missing_trip.zip");
    let other = include_bytes!("fixtures/ordered.zip");
    let result = build_from_bytes(
        GRID,
        &[
            ("bad.zip", first),
            ("good.zip", other),
            ("missing.zip", second),
            ("other.zip", first),
        ],
        &BuildOptions::default(),
    );
    let err = result.expect_err("invalid archives cannot publish a graph");
    assert_eq!(
        err.high_priority_gtfs_errors().unwrap(),
        vec![
            (Path::new("bad.zip"), 70),
            (Path::new("missing.zip"), 1),
            (Path::new("other.zip"), 70)
        ]
    );
}
