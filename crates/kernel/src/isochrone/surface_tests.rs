//! Public values must stay independent of the number of stored layers.
use super::*;

const ORIGINS: &[(f64, f64)] = &[(38.90, -77.05), (0., 0.), (38.90, -77.05)];
const PERCENTILES: &[i32] = &[90, 50, 25, 50, 10];

fn check_layers(surface: &TravelTimeSurface, count: usize) {
    assert_eq!(surface.n_origins(), ORIGINS.len());
    assert_eq!(surface.percentiles(), [10, 25, 50, 50, 90]);
    let cells = surface.grid().n_cells();
    assert_eq!(surface.minutes.len(), count * cells * ORIGINS.len());
    for k in 0..PERCENTILES.len() {
        assert_eq!(surface.minutes(0, k), surface.minutes(2, k));
        assert!(surface.minutes(1, k).iter().all(|&m| m == i32::MAX));
    }
}

#[test]
fn street_and_transit_store_one_layer_per_distinct_sample_rank() {
    let net = crate::test_support::transfer_network();
    let street = crate::street_travel_time_surface(
        &net,
        ORIGINS,
        Mode::Walk,
        &Default::default(),
        PERCENTILES,
        10,
    )
    .unwrap();
    check_layers(&street, 1);
    let mut p = TransitParams {
        date: 20260715,
        departure_time: 28_500,
        time_window: 2,
        draws_per_minute: 5,
        seed: Some(91),
        n_threads: 3,
        percentiles: PERCENTILES.to_vec(),
        ..Default::default()
    };
    for (minutes, layers) in [(1, 1), (2, 2), (4, 3), (10, 4)] {
        p.time_window = minutes;
        let transit = crate::transit_travel_time_surface(&net, ORIGINS, &p, 10).unwrap();
        check_layers(&transit, layers);
    }
}

#[test]
fn surfaces_and_contours_match_the_individual_percentile_calls() {
    let net = crate::test_support::transfer_network();
    let mut p = TransitParams {
        date: 20260715,
        departure_time: 28_500,
        time_window: 2,
        draws_per_minute: 2,
        seed: Some(91),
        n_threads: 3,
        percentiles: PERCENTILES.to_vec(),
        ..Default::default()
    };
    let surface = crate::transit_travel_time_surface(&net, ORIGINS, &p, 10).unwrap();
    let cutoffs = [45.0, 15.0, 30.0];
    let actual = isochrone_polygons(&surface, &cutoffs).unwrap();
    assert_eq!(
        actual.len(),
        ORIGINS.len() * PERCENTILES.len() * cutoffs.len()
    );
    assert!(actual.iter().any(|entry| !entry.polygons.is_empty()));
    assert!(actual
        .iter()
        .filter(|entry| entry.origin == 1)
        .all(|entry| entry.polygons.is_empty()));
    p.n_threads = 1;
    for (k, &percentile) in surface.percentiles().iter().enumerate() {
        p.percentiles = vec![percentile];
        let single = crate::transit_travel_time_surface(&net, ORIGINS, &p, 10).unwrap();
        let contours = isochrone_polygons(&single, &cutoffs).unwrap();
        for i in 0..ORIGINS.len() {
            assert_eq!(surface.minutes(i, k), single.minutes(i, 0));
            let start = (i * PERCENTILES.len() + k) * cutoffs.len();
            assert_eq!(
                &actual[start..start + cutoffs.len()],
                &contours[i * cutoffs.len()..(i + 1) * cutoffs.len()]
            );
        }
    }
}
#[test]
fn headways_and_fares_use_every_draw_to_choose_the_rank() {
    let scheduled = crate::test_support::transfer_network();
    let headways = crate::build_from_bytes(
        include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "headways.zip",
            include_bytes!("../../../../tests/fixtures/headways.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let p = TransitParams {
        date: 20260715,
        departure_time: 28_500,
        time_window: 2,
        draws_per_minute: 5,
        seed: Some(73),
        n_threads: 2,
        percentiles: PERCENTILES.to_vec(),
        ..Default::default()
    };
    for (net, priced) in [(&headways, false), (&scheduled, true)] {
        let mut p = p.clone();
        if priced {
            p.fare_structure = Some(
                crate::setup_fare_structure(net, 2.0, "GENERIC")
                    .unwrap()
                    .into(),
            );
        }
        let surface = crate::transit_travel_time_surface(net, ORIGINS, &p, 10).unwrap();
        check_layers(&surface, 4);
        for (k, &percentile) in surface.percentiles().iter().enumerate() {
            let mut one = p.clone();
            one.n_threads = 1;
            one.percentiles = vec![percentile];
            let reference = crate::transit_travel_time_surface(net, ORIGINS, &one, 10).unwrap();
            for i in 0..ORIGINS.len() {
                assert_eq!(surface.minutes(i, k), reference.minutes(i, 0));
            }
        }
    }
}

#[test]
fn equal_surfaces_can_use_different_layer_counts() {
    let network = crate::test_support::transfer_network();
    let grid = WebMercatorGrid::for_network(&network, 10).unwrap();
    let make = |samples, n: usize| TravelTimeSurface {
        grid,
        n_origins: 2,
        layers: Layers::new(PERCENTILES, samples),
        minutes: vec![30; n * 2 * grid.n_cells()],
    };
    let a = make(1, 1);
    let mut b = make(10, 4);
    assert_eq!(a, b);
    *b.minutes.last_mut().unwrap() = UNREACHED;
    assert_ne!(a, b);
}

#[test]
fn all_requested_percentiles_match_direct_selection_on_every_sample_count() {
    let positions = [1, 25, 50, 75, 99];
    for draws in (1..=200).chain([511, 512, 1025]) {
        let layout = Layers::new(&positions, draws);
        let mut row = vec![UNREACHED; layout.width(3).unwrap()];
        let times: Vec<i32> = (0..draws)
            .rev()
            .map(|j| if j % 5 == 1 { UNREACHED } else { j as i32 * 61 })
            .collect();
        layout.record(&mut row, 3, 0, &mut times.clone());
        layout.record(&mut row, 3, 1, &mut [99]);
        layout.record(&mut row, 3, 2, &mut vec![UNREACHED; draws]);
        let mut sorted = times;
        sorted.sort_unstable();
        for (k, &pct) in positions.iter().enumerate() {
            let index = crate::transit::matrix::percentile_index(pct, draws).min(draws - 1);
            let seconds = sorted[index];
            let minute = if seconds == UNREACHED {
                UNREACHED
            } else {
                seconds / 60
            };
            let start = layout.index(0, k) * 3;
            assert_eq!(row[start..start + 3], [minute, 1, UNREACHED]);
        }
    }
}
