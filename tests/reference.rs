//! Differential tests against independent snapshots of the same synthetic inputs.
#[path = "support/baselines.rs"]
mod baselines;
#[path = "reference/schedules.rs"]
mod schedules;
#[path = "reference/surfaces.rs"]
mod surfaces;
use baselines::Rows;
use viafold_kernel as compact;
const GRID: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const TIMETABLE: &[u8] = include_bytes!("fixtures/fixture.zip");
const HEADWAYS: &[u8] = include_bytes!("fixtures/headways.zip");
const FEEDS: [&[u8]; 4] = [
    TIMETABLE,
    HEADWAYS,
    include_bytes!("fixtures/dense.zip"),
    include_bytes!("fixtures/loop_frequencies.zip"),
];
type Point = (f64, f64);

fn points() -> Vec<Point> {
    let mut points = vec![(38.90, -77.05), (38.905, -77.04), (38.91, -77.03), (0., 0.)];
    // Include vertices, mid-edge, endpoints, off-street and an unlinked point.
    for i in 0..27 {
        points.push((
            38.9 + (i * 37 % 100) as f64 / 10000.,
            -77.05 + (i * 13 % 200) as f64 / 10000.,
        ));
    }
    points
}

fn network(feed: &[u8]) -> compact::Network {
    compact::build_from_bytes(GRID, &[("feed.zip", feed)], &Default::default()).unwrap()
}

#[test]
fn remove_resident_trees_without_trusting_corrupt_files() {
    let mut tiny = network(TIMETABLE).to_bytes();
    // Serialized length observed with the original per-vertex tables.
    const PREVIOUS_BYTES: usize = 17_216;
    assert!(
        tiny.len() < PREVIOUS_BYTES,
        "redundant vertex tables are still serialized"
    );
    let mut legacy = tiny.clone();
    legacy[..8].copy_from_slice(b"\x89ARCHIVE");
    assert!(compact::Network::from_bytes(&legacy).is_err());
    assert_eq!(
        compact::Network::from_bytes(&tiny).unwrap().to_bytes(),
        tiny
    );
    let n = tiny.len();
    for at in [0, 8, 56, 64, n / 2, n - 1] {
        tiny[at] ^= 1;
        assert!(compact::Network::from_bytes(&tiny).is_err());
        tiny[at] ^= 1;
    }
    assert!(compact::Network::from_bytes(&tiny[..n - 1]).is_err());
}

#[test]
fn compare_every_matrix_cell_at_different_speeds_loads_and_seeds() {
    let pts = points();
    let answers: Rows<Vec<Option<u32>>> =
        serde_json::from_str(include_str!("reference/matrix.json")).unwrap();
    for (f, feed) in FEEDS.into_iter().enumerate() {
        let a = network(feed);
        let reopened = compact::Network::from_bytes(&a.to_bytes()).unwrap();
        for (i, (start, speed, walk)) in [
            (28500, 3.6, 5),
            (14400, 3.6, 12),
            (77400, 3.6, 12),
            (27900, 4.2, 12),
            (28739, 2.1, 10),
            (28500, 3.6, 5),
        ]
        .into_iter()
        .enumerate()
        {
            let mut p = compact::TransitParams::default();
            p.date = 20260715;
            p.departure_time = start;
            p.time_window = 3;
            p.draws_per_minute = 2;
            p.percentiles = vec![10, 50, 90];
            p.max_walk_time = walk;
            p.walk_speed = speed;
            p.max_trip_duration = 60;
            p.n_threads = if i % 2 == 0 { 1 } else { 3 };
            p.seed = Some(200 + i as i32);
            let expected = answers.cells(&format!("{f}_{i}"));
            for net in [&a, &reopened] {
                let got = compact::transit_travel_time_matrix(net, &pts, &pts, &p).unwrap();
                assert_eq!(got.as_slice(), expected.as_slice());
            }
        }
    }
}

#[test]
fn grid_walks_match_every_reference_cell_and_percentile() {
    type GridRow = (usize, Vec<(usize, i32)>);
    let answers: Rows<GridRow> =
        serde_json::from_str(include_str!("reference/surface.json")).unwrap();
    let places = points();
    let places = &places[..5];
    for (f, feed) in FEEDS.into_iter().enumerate() {
        let a = network(feed);
        for (start, minutes, speed, zoom) in [
            (28500, 5, 3.6, 12),
            (30000, 19, 4.52, 10),
            (77400, 3, 1.3, 11),
        ] {
            let mut p = compact::TransitParams::default();
            p.date = 20260715;
            p.departure_time = start;
            p.time_window = 4;
            p.draws_per_minute = 3;
            p.percentiles = vec![90, 10, 50];
            p.max_walk_time = minutes;
            p.max_trip_duration = 60;
            p.walk_speed = speed;
            p.seed = Some(27);
            p.n_threads = 1;
            let actual = compact::transit_travel_time_surface(&a, places, &p, zoom).unwrap();
            for workers in [2, 4] {
                p.n_threads = workers;
                let parallel = compact::transit_travel_time_surface(&a, places, &p, zoom).unwrap();
                assert_eq!(parallel, actual, "feed {f}, zoom {zoom}, workers {workers}");
            }
            let rows: Vec<_> = answers.case(&format!("{f}_{zoom}")).collect();
            assert_eq!(rows.len(), places.len() * 3);
            // The reference normalizes percentiles before emitting grid rows.
            assert_eq!(actual.percentiles(), [10, 50, 90]);
            for i in 0..places.len() {
                for k in 0..3 {
                    let (count, values) = rows[i * 3 + k];
                    assert_eq!(actual.grid().n_cells(), *count);
                    let mut expected = vec![i32::MAX; *count];
                    for &(cell, time) in values {
                        assert_eq!(expected[cell], i32::MAX);
                        expected[cell] = time;
                    }
                    assert_eq!(
                        actual.minutes(i, k),
                        expected,
                        "origin {i}, percentile {k}, zoom {zoom}"
                    );
                }
            }
        }
    }
}

#[test]
fn reordered_independent_windows_match_the_reference_in_every_chunk_and_percentile() {
    let times: Rows<Vec<Option<u32>>> =
        serde_json::from_str(include_str!("reference/batch.json")).unwrap();
    let accessibility: Rows<Vec<f64>> =
        serde_json::from_str(include_str!("reference/scores.json")).unwrap();
    let mut pts = points();
    pts.push(pts[0]);
    let weights = vec![
        vec![1.; pts.len()],
        (0..pts.len()).map(|i| (i % 5) as f64).collect(),
    ];
    for (f, feed) in FEEDS.into_iter().enumerate() {
        let net = network(feed);
        for threads in [1, 3] {
            let mut p = compact::TransitParams::default();
            p.date = 20260715;
            p.departure_time = 27779;
            p.time_window = 4;
            p.draws_per_minute = 3;
            p.percentiles = vec![90, 10, 50];
            p.max_walk_time = 6;
            p.walk_speed = 4.2;
            p.max_trip_duration = 60;
            p.n_threads = threads;
            p.seed = Some(9876);
            let mut batch = compact::TransitBatch::new(&net, &pts, &pts, &p)
                .unwrap()
                .reuse_access();
            for start in [27779, 77400, 28861, 14400, 28200, 27779, 27779] {
                let key = format!("{f}_{start}");
                let minutes = times.cells(&key);
                let scores = accessibility.cells(&key);
                assert_eq!(minutes.len(), pts.len() * pts.len() * p.percentiles.len());
                assert_eq!(
                    scores.len(),
                    pts.len() * weights.len() * p.percentiles.len()
                );
                // Include overlaps, repeated/unlinked points and a partial last chunk.
                for part in [15..pts.len(), 0..7, 7..15, 1..6] {
                    let got = batch.matrix(start, part.clone()).unwrap();
                    let width = pts.len() * p.percentiles.len();
                    assert_eq!(
                        got.as_slice(),
                        &minutes.as_slice()[part.start * width..part.end * width]
                    );
                    let got = batch
                        .accessibility(start, part.clone(), &weights, &Default::default())
                        .unwrap();
                    let width = weights.len() * p.percentiles.len();
                    assert_eq!(got.values(), &scores[part.start * width..part.end * width]);
                }
            }
        }
    }
}

#[test]
fn an_invalid_batch_call_does_not_change_later_windows_or_leak_modes() {
    let net = network(HEADWAYS);
    let pts = points();
    for mode in [
        compact::Mode::Walk,
        compact::Mode::Bicycle,
        compact::Mode::Car,
    ] {
        let mut p = compact::TransitParams::default();
        p.date = 20260715;
        p.departure_time = 28600;
        p.max_trip_duration = 45;
        p.n_threads = 2;
        p.mode = mode;
        p.seed = Some(14);
        let mut batch = compact::TransitBatch::new(&net, &pts, &pts, &p)
            .unwrap()
            .reuse_access();
        let first = batch.matrix(28600, 0..pts.len()).unwrap();
        assert!(batch.matrix(-1, 0..1).is_err());
        assert!(batch.matrix(i32::MAX, 0..1).is_err());
        assert!(batch.matrix(28300, pts.len()..pts.len() + 1).is_err());
        assert!(
            batch
                .accessibility(28200, 0..1, &[vec![1.]], &Default::default())
                .is_err()
        );
        assert_eq!(batch.matrix(28300, 1..1).unwrap().n_origins(), 0);
        let mut changed = p.clone();
        changed.departure_time = 28200;
        let expected = compact::transit_travel_time_matrix(&net, &pts, &pts, &changed).unwrap();
        assert_eq!(batch.matrix(28200, 0..pts.len()).unwrap(), expected);
        assert_eq!(batch.matrix(28600, 0..pts.len()).unwrap(), first);
        p.cancel.cancel();
        assert_eq!(
            batch.matrix(28600, 0..pts.len()).unwrap_err(),
            compact::RouteError::Cancelled
        );
    }
}

#[test]
fn shared_opportunity_columns_keep_missing_values_and_skip_them_per_destination() {
    let net = network(TIMETABLE);
    let pts = points();
    let mut p = compact::TransitParams::default();
    p.date = 20260715;
    p.departure_time = 28500;
    let mut batch = compact::TransitBatch::new(&net, &pts, &pts, &p)
        .unwrap()
        .reuse_access();
    let mut weights = vec![vec![0.; pts.len()], vec![1.; pts.len()]];
    weights[1][0] = f64::NAN;
    weights[0][1] = f64::NAN;
    weights[1][1] = f64::NAN;
    let scores = batch
        .accessibility(28500, 0..pts.len(), &weights, &Default::default())
        .unwrap();
    assert!(weights[1][0].is_nan() && weights[0][1].is_nan());
    for col in &mut weights {
        for v in col.iter_mut().filter(|v| v.is_nan()) {
            *v = 0.;
        }
    }
    assert_eq!(
        scores,
        batch
            .accessibility(28500, 0..pts.len(), &weights, &Default::default())
            .unwrap()
    );
    weights[1][2] = f64::INFINITY;
    assert!(
        batch
            .accessibility(28500, 0..1, &weights, &Default::default())
            .is_err()
    );
}

#[test]
fn the_last_row_of_a_repeated_sequence_supplies_the_entire_call_and_shape_point() {
    let a = network(include_bytes!("fixtures/ordered.zip"));
    let b = network(include_bytes!("fixtures/shuffled.zip"));
    assert_eq!(a.to_bytes(), b.to_bytes());
    let actual = compact::transit_patterns(&b, true).unwrap();
    let times = actual.stop_times.unwrap();
    assert_eq!(times.arrival, [28800, 29400, 29700, 30600]);
    assert_eq!(times.departure, [28800, 29400, 29700, 30600]);
    assert_eq!(
        actual.patterns.shape_id,
        [Some("out".into()), Some("in".into())]
    );
    assert_eq!(
        actual.pattern_stops.shape_dist,
        [0.0, 1044.9655314904667, 0.0, 1066.6009583018001].map(Some)
    );
}

#[test]
fn common_feed_checks_keep_original_row_numbers_priorities_and_values() {
    let issues: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("reference/issues.json")).unwrap();
    let feeds = [
        &include_bytes!("fixtures/ordered.zip")[..],
        &include_bytes!("fixtures/shuffled.zip")[..],
        &include_bytes!("fixtures/invalid_records.zip")[..],
        &include_bytes!("fixtures/evidence.zip")[..],
        HEADWAYS,
    ];
    assert_eq!(feeds.len(), issues.len());
    for (feed, expected) in feeds.into_iter().zip(issues) {
        let errors = compact::gtfs_errors("network.zip", feed)
            .unwrap()
            .iter()
            .map(|issue| {
                (
                    issue.file().map(str::to_owned),
                    issue.line(),
                    issue.error_type(),
                    issue.field().map(str::to_owned),
                    issue.id().map(str::to_owned),
                    format!("{:?}", issue.priority()),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(serde_json::to_value(errors).unwrap(), expected);
    }
}

#[test]
fn linked_trips_require_the_vehicle_id_even_when_the_legacy_checker_accepts_the_feed() {
    // Viafold validates the terminals of type 4 and 5 transfers.
    // The legacy check reported four medium EmptyFieldError entries for these rows.
    let bytes = include_bytes!("fixtures/missing_trip.zip");
    let ours = compact::gtfs_errors("network.zip", bytes).unwrap();
    assert_eq!(ours.len(), 1);
    assert_eq!(ours[0].priority(), compact::GtfsErrorPriority::High);
    assert_eq!(ours[0].error_type(), "MissingLinkedTrip");
    assert_eq!(ours[0].field(), Some("to_trip_id"));
    assert_eq!(ours[0].line(), 2);
}
