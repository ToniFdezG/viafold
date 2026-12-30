//! Boarding boundaries, ride limits and final transfer arithmetic.
use super::frequency::next_departure;
use super::*;
use crate::{build_from_bytes, BuildOptions, Network};

pub(super) fn graph(feed: &[u8]) -> Network {
    build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[("city.zip", feed)],
        &BuildOptions::default(),
    )
    .unwrap()
}

pub(super) fn request(seed: i32, max_fare: i32) -> McRequest {
    McRequest {
        from_time: 28_500,
        to_time: 28_620,
        max_trip_s: 3600,
        max_rides: 3,
        max_fare,
        monte_carlo_draws: 6,
        walk_mms: 1000.,
        seed: Some(seed),
        origin: (0., 0.),
    }
}

pub(super) fn calculator(layer: &TransitLayer, base: f64, transfers: bool) -> FareCalculator {
    let mut fares = crate::fares::setup_fare_structure(layer, base, "GENERIC").unwrap();
    fares.max_discounted_transfers = if transfers { 2. } else { 0. };
    fares.transfer_time_allowance = 2.;
    fares.fares_per_type[0].allow_same_route_transfer = true;
    FareCalculator::new(&fares, layer).unwrap()
}

#[test]
fn match_individual_departures_before_at_and_after_each_clock() {
    for h in [1, 2, 7, 60, 127] {
        for offset in 0..h {
            for length in [1, h - 1, h, h + 1, 3 * h + 5] {
                for base in [-400_i64, 0, 86_399] {
                    let first = base + i64::from(offset);
                    let end = base + i64::from(length);
                    let runs = (first..=end).step_by(h as usize).collect::<Vec<_>>();
                    for t in (base - 1)..=(end + 1) {
                        let expect = runs.iter().copied().find(|&at| at >= t).map(|at| at as i32);
                        assert_eq!(next_departure(first, end, h, t), expect);
                    }
                }
            }
        }
    }
}

#[test]
fn long_windows_skip_missed_vehicles_without_wrapping_a_clock() {
    let last = i64::from(i32::MAX);
    assert_eq!(next_departure(0, last, 1, last), Some(i32::MAX));
    assert_eq!(next_departure(0, last, 2, last), None);
    assert_eq!(next_departure(last + 1, last + 2, 5, last), None);
    assert_eq!(next_departure(-last, last, 2, last), Some(i32::MAX));
    assert_eq!(next_departure(10, 90, 40, 90), Some(90));
    assert_eq!(next_departure(10, 90, 40, 91), None);
}

fn stop(layer: &TransitLayer, suffix: &str) -> u32 {
    layer
        .stop_ids
        .iter()
        .position(|id| id.ends_with(suffix))
        .unwrap() as u32
}

#[test]
fn the_largest_allowed_ride_limit_does_not_wrap_or_end_after_one_ride() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/fixture.zip"));
    let (layer, data) = net.transit_parts().unwrap();
    let calc = calculator(layer, 2.50, false);
    let cancel = CancelToken::new();
    let schedules = Schedules::new(
        layer,
        vec![true; layer.patterns.len()],
        vec![true; layer.services.len()],
        &cancel,
    )
    .unwrap();
    let access = [(stop(layer, ":A"), 0)];
    let run = |max_rides| {
        let req = McRequest {
            max_rides,
            ..request(7, 10_000)
        };
        let mut bags = Bags::default();
        let mut router = McRaptor::new(layer, &data.transfers, &schedules, &req, &calc, &mut bags);
        let mut rows = Vec::new();
        router
            .route(&access, &cancel, |_, times| rows.push(times.to_vec()))
            .unwrap();
        rows
    };
    let destination = stop(layer, ":B") as usize;
    let expected = run(2);
    assert_eq!(expected.len(), 6);
    assert!(expected.iter().all(|row| row[destination] != UNREACHED));
    assert!(run(1).iter().all(|row| row[destination] == UNREACHED));
    assert_eq!(expected, run(i32::MAX as usize));
}

#[test]
fn the_last_transfer_preserves_clock_errors_even_at_the_slowest_speed() {
    let net = graph(include_bytes!("../../../../../tests/fixtures/fixture.zip"));
    let (layer, _) = net.transit_parts().unwrap();
    let calc = calculator(layer, 2.50, false);
    let cancel = CancelToken::new();
    let schedules = Schedules::new(
        layer,
        vec![true; layer.patterns.len()],
        vec![true; layer.services.len()],
        &cancel,
    )
    .unwrap();
    let req = McRequest {
        max_rides: 1,
        walk_mms: 1.0,
        ..request(7, 10_000)
    };
    assert!(!req.walks_fit_clock());
    let start = stop(layer, ":A");
    let transfer = stop(layer, ":X");
    let run = |distance| {
        let mut rows = vec![Vec::new(); layer.stop_ids.len()];
        rows[transfer as usize].push((start, distance));
        let transfers = rows.into();
        let mut bags = Bags::default();
        let mut router = McRaptor::new(layer, &transfers, &schedules, &req, &calc, &mut bags);
        router.route(&[(start, 0)], &cancel, |_, _| {})
    };
    // Arrival at 08:10, plus one second per millimetre.
    let boundary = i32::MAX - (8 * 3600 + 10 * 60);
    assert_eq!(run(boundary - 1), Ok(()));
    assert_eq!(run(boundary), Ok(()));
    assert!(
        matches!(run(boundary + 1), Err(RouteError::Invalid(reason)) if reason.contains("earlier"))
    );
}
