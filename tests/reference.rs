//! Differential tests against the published Peabiru core. Deliberately keep
//! the original router out of the production binary.
use viafold_kernel as compact;
const GRID: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const TIMETABLE: &[u8] = include_bytes!("fixtures/fixture.zip");
const HEADWAYS: &[u8] = include_bytes!("fixtures/headways.zip");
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

fn networks(feed: &[u8]) -> (compact::Network, peabiru_core::Network) {
    let inputs = &[("feed.zip", feed)];
    let actual =
        compact::build_from_bytes(GRID, inputs, &compact::BuildOptions::default()).unwrap();
    let expected =
        peabiru_core::build_from_bytes(GRID, inputs, &peabiru_core::BuildOptions::default())
            .unwrap();
    (actual, expected)
}

#[test]
fn remove_resident_trees_without_trusting_corrupt_files() {
    let (a, b) = networks(TIMETABLE);
    let mut tiny = a.to_bytes();
    let legacy = b.to_bytes();
    assert!(
        tiny.len() < legacy.len(),
        "redundant vertex tables are still serialized"
    );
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
    for feed in [TIMETABLE, HEADWAYS, include_bytes!("fixtures/dense.zip")] {
        let (a, b) = networks(feed);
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
            macro_rules! parameters {
                ($c:ident) => {{
                    let mut p = $c::TransitParams::default();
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
                    p
                }};
            }
            let expected = peabiru_core::transit_travel_time_matrix(
                &b,
                &pts,
                &pts,
                &parameters!(peabiru_core),
            )
            .unwrap();
            for net in [&a, &reopened] {
                let got =
                    compact::transit_travel_time_matrix(net, &pts, &pts, &parameters!(compact))
                        .unwrap();
                assert_eq!(got.as_slice(), expected.as_slice());
            }
        }
    }
}

#[test]
fn grid_walks_match_every_reference_cell_and_percentile() {
    let places = points();
    let places = &places[..5];
    for feed in [TIMETABLE, HEADWAYS, include_bytes!("fixtures/dense.zip")] {
        let (a, b) = networks(feed);
        for (start, minutes, speed, zoom) in [
            (28500, 5, 3.6, 12),
            (30000, 19, 4.52, 10),
            (77400, 3, 1.3, 11),
        ] {
            macro_rules! surface {
                ($c:ident,$net:expr) => {{
                    let mut p = $c::TransitParams::default();
                    p.date = 20260715;
                    p.departure_time = start;
                    p.time_window = 4;
                    p.draws_per_minute = 3;
                    p.percentiles = vec![90, 10, 50];
                    p.max_walk_time = minutes;
                    p.max_trip_duration = 60;
                    p.walk_speed = speed;
                    p.seed = Some(27);
                    p.n_threads = 2;
                    $c::transit_travel_time_surface($net, places, &p, zoom).unwrap()
                }};
            }
            let expected = surface!(peabiru_core, &b);
            let actual = surface!(compact, &a);
            assert_eq!(actual.grid().n_cells(), expected.grid().n_cells());
            assert_eq!(actual.percentiles(), expected.percentiles());
            for i in 0..places.len() {
                for k in 0..3 {
                    assert_eq!(
                        actual.minutes(i, k),
                        expected.minutes(i, k),
                        "origin {i}, percentile {k}, zoom {zoom}"
                    );
                }
            }
        }
    }
}
