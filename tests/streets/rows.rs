//! Cross-check multiple producers of the same travel times. The
//! references take the separate hierarchy or full point matrix path.
use super::{CarSpeeds, Mode, Network, RouteParams, StreetEngine, axis, k, network};

const ZOOM: i32 = 10;
const PERCENTILES: &[i32] = &[90, 50, 50, 10];

#[test]
fn every_street_surface_cell_agrees_with_a_matrix_after_reload() {
    let source = network();
    let net = Network::from_bytes(&source.to_bytes()).unwrap();
    let grid = k::WebMercatorGrid::for_network(&net, ZOOM).unwrap();
    let targets = grid.cell_centers();
    let origins = &axis()[..9];
    for mode in [Mode::Walk, Mode::Bicycle, Mode::Car] {
        let mut p = RouteParams::default();
        p.max_trip_duration = 240;
        p.n_threads = 1;
        p.engine = StreetEngine::Hierarchy;
        let reference = k::street_travel_time_matrix(&source, origins, &targets, mode, &p).unwrap();
        assert!(reference.as_slice().iter().any(Option::is_some));
        assert!(reference.row(3).iter().all(Option::is_none));
        for workers in [1, 2, 4] {
            p.n_threads = workers;
            let surface =
                k::street_travel_time_surface(&net, origins, mode, &p, PERCENTILES, ZOOM).unwrap();
            assert_eq!(surface.grid(), &grid);
            assert_eq!(surface.n_origins(), origins.len());
            assert_eq!(surface.percentiles(), [10, 50, 50, 90]);
            for i in 0..origins.len() {
                let minutes = reference
                    .row(i)
                    .iter()
                    .map(|t| t.map_or(i32::MAX, |v| v as i32))
                    .collect::<Vec<_>>();
                for j in 0..PERCENTILES.len() {
                    assert_eq!(
                        surface.minutes(i, j),
                        minutes,
                        "{mode:?} at origin {i}, percentile {j}"
                    );
                }
            }
        }
    }
}

#[test]
fn street_scores_match_independent_sums_in_destination_order() {
    let net = network();
    let points = axis();
    let origins = &points[..13];
    let opportunities = [
        (0..points.len()).map(|i| (i % 7) as f64 / 3.0).collect(),
        (0..points.len())
            .map(|i| if i % 4 == 0 { 0.0 } else { 1.0 })
            .collect(),
    ];
    let destinations = k::Destinations::new(&points, &opportunities);
    let mut scores = k::AccessibilityParams::default();
    scores.cutoffs = vec![40, 0, 5, 1, 5, 20];
    for mode in [Mode::Walk, Mode::Bicycle, Mode::Car] {
        let mut p = RouteParams::default();
        p.engine = StreetEngine::Hierarchy;
        p.n_threads = 1;
        let base = k::street_travel_time_matrix(&net, origins, &points, mode, &p).unwrap();
        let reference = if mode == Mode::Car {
            // Compare an isolated speed change against a full point query.
            let ways = super::car_ways(&net);
            p.scenario.car_speeds =
                CarSpeeds::ScaleByWay(ways.into_iter().map(|id| (id, 0.5)).collect());
            let changed = k::street_travel_time_matrix(&net, origins, &points, mode, &p).unwrap();
            assert_ne!(base.as_slice(), changed.as_slice());
            changed
        } else {
            base
        };
        for workers in [1, 4] {
            p.n_threads = workers;
            let actual = k::street_accessibility(
                &net,
                origins,
                &destinations,
                mode,
                &p,
                PERCENTILES,
                &scores,
            )
            .unwrap();
            assert_eq!(actual.cutoffs(), [0, 1, 5, 5, 20, 40]);
            assert_eq!(actual.percentiles(), [10, 50, 50, 90]);
            for i in 0..origins.len() {
                let minutes = reference.row(i);
                for (column, weights) in opportunities.iter().enumerate() {
                    check_scores(&actual, i, column, minutes, weights);
                }
            }
        }
    }
}

fn check_scores(
    actual: &k::Accessibility,
    origin: usize,
    column: usize,
    minutes: &[Option<u32>],
    weights: &[f64],
) {
    for (c, &limit) in actual.cutoffs().iter().enumerate() {
        // With whole-minute cutoffs, floor(seconds / 60) < c
        // is equivalent to seconds < 60 * c.
        let expected = minutes
            .iter()
            .zip(weights)
            .filter_map(|(time, &weight)| time.filter(|&t| t < limit as u32).map(|_| weight))
            .sum::<f64>();
        for pct in 0..PERCENTILES.len() {
            assert_eq!(
                actual.get(origin, column, pct, c),
                expected,
                "origin {origin}, cutoff {limit}"
            );
        }
    }
}

#[test]
fn empty_axes_invalid_percentiles_and_cancelled_queries_stay_distinct() {
    let net = network();
    let points = axis();
    let mut p = RouteParams::default();
    p.engine = StreetEngine::Search;
    p.n_threads = 4;
    let mode = Mode::Walk;
    for (from, to) in [(&points[..], &[][..]), (&[][..], &points[..])] {
        let result = k::street_travel_time_matrix(&net, from, to, mode, &p).unwrap();
        assert!(result.as_slice().is_empty());
    }
    let surface = |origins: &[_], pct: &[i32]| {
        k::street_travel_time_surface(&net, origins, mode, &p, pct, ZOOM)
    };
    assert_eq!(surface(&[], PERCENTILES).unwrap().n_origins(), 0);
    for invalid in [&[][..], &[0][..], &[100][..]] {
        assert!(matches!(
            surface(&points, invalid),
            Err(k::RouteError::Invalid(_))
        ));
    }
    p.cancel.cancel();
    assert!(matches!(
        surface(&points, PERCENTILES),
        Err(k::RouteError::Cancelled)
    ));
    let weights = [vec![1.0; points.len()]];
    let dest = k::Destinations::new(&points, &weights);
    assert!(matches!(
        k::street_accessibility(
            &net,
            &points,
            &dest,
            mode,
            &p,
            PERCENTILES,
            &Default::default()
        ),
        Err(k::RouteError::Cancelled)
    ));
}
