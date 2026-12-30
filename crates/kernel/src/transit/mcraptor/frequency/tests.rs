//! Compare every active template and fare state with enumerated vehicles.
use super::*;
use crate::fares::{FareCalculator, FareProgress};
use crate::transit::events::EventTimes;
use crate::transit::layer::{FrequencyEntry, TransitLayer};
use crate::transit::mcraptor::{Bags, McRequest, Schedules, Service};
use crate::{build_from_bytes, BuildOptions, CancelToken, Network};

fn graph(feed: &[u8]) -> Network {
    build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[("city.zip", feed)],
        &BuildOptions::default(),
    )
    .unwrap()
}

fn request(seed: i32, max_fare: i32) -> McRequest {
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

#[test]
fn cancellation_during_the_final_draw_cannot_return_success() {
    let net = graph(include_bytes!(
        "../../../../../../tests/fixtures/headways.zip"
    ));
    let (layer, data) = net.transit_parts().unwrap();
    let allowed = vec![true; layer.patterns.len()];
    let active = vec![true; layer.services.len()];
    let cancel = CancelToken::new();
    let schedules = Schedules::new(layer, allowed, active, &cancel).unwrap();
    let req = McRequest {
        monte_carlo_draws: 1,
        ..request(7, 500)
    };
    let calc = calculator(layer, 2.50, false);
    let mut bags = Default::default();
    let mut router = McRaptor::new(layer, &data.transfers, &schedules, &req, &calc, &mut bags);
    let mut draws = 0;
    let result = router.route(&[(0, 0)], &cancel, |_, _| {
        draws += 1;
        cancel.cancel();
    });
    assert_eq!(draws, 1);
    assert_eq!(result, Err(crate::RouteError::Cancelled));
}

#[test]
fn cancellation_inside_one_boarding_stops_reading_periods() {
    let periods = [FrequencyEntry {
        start: 0,
        end: 75,
        headway: 60,
        exact: false,
    }; RECORDS_PER_CHECK * 3];
    let cancel = CancelToken::new();
    let seen = std::cell::Cell::new(0);
    let result = first_boarding(&periods, 0, 60, &cancel, |i| {
        if i == 0 {
            cancel.cancel();
        }
        seen.set(i + 1);
        0
    });
    assert!(
        seen.get() <= RECORDS_PER_CHECK,
        "read {} periods",
        seen.get()
    );
    assert_eq!(result, Err(RouteError::Cancelled));
}

#[test]
fn the_horizon_needs_an_ordered_suffix_and_checked_shifted_clocks() {
    let v = [0, 5, 4, 8];
    assert_eq!(first_arrival(&v, 0, false, 7, 0), None);
    assert_eq!(first_arrival(&v, 1, true, -1, 3), Some(3));
    assert_eq!(first_arrival(&v, 1, true, -1, 4), None);
    assert_eq!(first_arrival(&v, 1, true, i32::MAX - 7, 0), None);
    assert_eq!(
        first_arrival(&v, 1, true, i32::MAX - 8, 0),
        Some(i32::MAX - 4)
    );
    assert_eq!(
        first_arrival(&[0, -1, 3], 0, true, i32::MIN, i32::MIN),
        None
    );
}

fn calculator(layer: &TransitLayer, base: f64, transfers: bool) -> FareCalculator {
    let mut fares = crate::fares::setup_fare_structure(layer, base, "GENERIC").unwrap();
    fares.max_discounted_transfers = if transfers { 2. } else { 0. };
    fares.transfer_time_allowance = 2.;
    fares.fares_per_type[0].allow_same_route_transfer = true;
    FareCalculator::new(&fares, layer).unwrap()
}

#[test]
fn every_stop_and_draw_matches_a_scan_retaining_all_boardings() {
    // One worker switches feeds, access stops, draws and fare policies.
    let mut reused = Default::default();
    for feed in [
        &include_bytes!("../../../../../../tests/fixtures/headways.zip")[..],
        &include_bytes!("../../../../../../tests/fixtures/dense.zip")[..],
        &include_bytes!("../../../../../../tests/fixtures/loop_frequencies.zip")[..],
    ] {
        let net = graph(feed);
        let (layer, data) = net.transit_parts().unwrap();
        let active = vec![true; layer.services.len()];
        let allowed = vec![true; layer.patterns.len()];
        let make =
            || Schedules::new(layer, allowed.clone(), active.clone(), &CancelToken::new()).unwrap();
        let fast = make();
        let mut full = make();
        let mut count = 0;
        for table in &mut full.tables {
            if let Service::Frequency(templates) = table {
                // Force the entire template through the general path.
                for t in templates.iter_mut() {
                    t.earliest_arrival = i32::MIN;
                    count += 1;
                }
            }
        }
        assert!(count > 0);
        let access = (0..layer.stop_ids.len())
            .map(|i| (i as u32, (i as i32 * 31) % 120))
            .collect::<Vec<_>>();
        for transfer in [false, true] {
            let calc = calculator(layer, 2.50, transfer);
            for cap in [249, 250, 499, 500] {
                for seed in [1, 7, 1729] {
                    let req = request(seed, cap);
                    let selected = match seed {
                        1 => &access[..],
                        7 => &access[..1],
                        _ => &access[1..],
                    };
                    let run = |schedules: &Schedules,
                               bags: &mut Bags,
                               stops: &[(u32, i32)],
                               abort: bool| {
                        let token = CancelToken::new();
                        let mut search =
                            McRaptor::new(layer, &data.transfers, schedules, &req, &calc, bags);
                        let mut rows = Vec::new();
                        let result = search.route(stops, &token, |i, times| {
                            rows.push((i, times.to_vec()));
                            if abort {
                                token.cancel();
                            }
                        });
                        if abort {
                            assert_eq!(result, Err(RouteError::Cancelled));
                            assert_eq!(rows.len(), 1);
                        } else {
                            result.unwrap();
                        }
                        rows
                    };
                    run(&fast, &mut reused, &access, true);
                    for stops in [selected, &[]] {
                        let expected = run(&full, &mut Default::default(), stops, false);
                        assert_eq!(run(&fast, &mut reused, stops, false), expected);
                    }
                }
            }
        }
    }
}

/// Keep every boarding. At every alighting recompute the fare and
/// try both lists in the same order as the candidate search.
fn enumerate(
    router: &mut McRaptor<'_>,
    pat: usize,
    before: &[(u32, i32)],
) -> Result<usize, crate::RouteError> {
    let p = &router.layer.patterns[pat];
    let mut boarded = Vec::<(usize, u32, i32, i32, i32)>::new();
    for (pos, &stop) in p.stops.iter().enumerate() {
        if p.dropoffs[pos] {
            for &(ti, s, at, time, shift) in &boarded {
                let arrival = p.trips[ti].arrivals()[pos].wrapping_add(shift);
                if router.add_state(
                    stop,
                    arrival,
                    FareFrom::Ride {
                        prior: (s, at),
                        pattern: pat as i32,
                        board_time: time,
                        memo: &mut None,
                    },
                )? {
                    router.touched_stops.set(stop as usize);
                }
            }
        }
        if !p.pickups[pos] {
            continue;
        }
        let (start, end) = router.before_range[stop as usize];
        for &(s, at) in &before[start as usize..end as usize] {
            for (ti, t) in p.trips.iter().enumerate() {
                if !router.schedules.active[t.service as usize] {
                    continue;
                }
                let local = t.departures()[pos];
                let times = t.frequencies.iter().enumerate().flat_map(|(e, period)| {
                    let first = i64::from(period.start)
                        + i64::from(local)
                        + i64::from(router.offsets.get(pat, ti, e));
                    let last = i64::from(period.end) + i64::from(local);
                    (first..=last).step_by(period.headway as usize)
                });
                let ready = i64::from(at) + 60;
                if let Some(time) = times
                    .filter(|&t| t >= ready)
                    .filter_map(|t| i32::try_from(t).ok())
                    .min()
                {
                    boarded.push((ti, s, at, time, time.wrapping_sub(local)));
                }
            }
        }
    }
    Ok(boarded.len())
}

/// Three slots are available to the draws. Keeping the last one active
/// while masking the middle one catches accidental offset renumbering.
fn layer_with_loops(base: &TransitLayer, irregular: bool) -> (TransitLayer, usize) {
    let mut layer = base.clone();
    let pi = layer
        .patterns
        .iter()
        .position(|p| p.has_frequencies)
        .unwrap();
    let p = &mut layer.patterns[pi];
    let trip = p.trips[0].clone();
    p.has_schedules = false;
    p.stops = [0, 1, 0, 1, 1, 0].into();
    p.pickups = [true, true, true, false, true, false].into();
    p.dropoffs = [false, true, false, true, true, true].into();
    p.trips = (0..3)
        .map(|i| {
            let mut t = trip.clone();
            t.service = if i == 1 { 1 } else { 0 };
            let mut arrivals = match i {
                0 => vec![-3, 40, 90, 110, 180, 220],
                1 => vec![0, 15, 37, 90, 93, 135],
                _ => vec![0, 55, 80, 89, 95, 100],
            };
            let mut departures = arrivals.clone();
            departures[0] = 0;
            departures[1] += 3;
            if irregular && i == 0 {
                arrivals[4] = -450;
            }
            t.times = EventTimes::new(arrivals, departures);
            t.frequencies = [(80, 140, 11), (-10, 65, 13)]
                .into_iter()
                .map(|(start, end, headway)| FrequencyEntry {
                    start: 28500 + start + i * 7,
                    end: 28500 + end + i * 7,
                    headway,
                    exact: i == 0,
                })
                .collect();
            t
        })
        .collect();
    (layer, pi)
}

fn seed_states(router: &mut McRaptor<'_>, pat: usize) -> Vec<(u32, i32)> {
    router.offsets.randomize(&CancelToken::new()).unwrap();
    router.departure = 28_500;
    router.round = 2;
    let mut before = Vec::new();
    for stop in 0..2 {
        let start = before.len() as u32;
        for (i, at) in [28480, 28481, 28480, 28558, 28561, 28584]
            .into_iter()
            .enumerate()
        {
            let mut progress = FareProgress::default();
            if i >= 3 {
                progress =
                    router
                        .calc
                        .ride(&progress, pat as i32, if i == 3 { 28490 } else { 28350 });
            }
            before.push((router.progress.len() as u32, at));
            router.progress.push(progress);
        }
        router.before_range[stop] = (start, before.len() as u32);
    }
    before
}

fn assert_same(fast: &McRaptor<'_>, literal: &McRaptor<'_>) {
    assert_eq!(fast.progress, literal.progress);
    assert_eq!(fast.bags.active().len(), literal.bags.active().len());
    assert!(fast.touched_stops.ones().eq(literal.touched_stops.ones()));
    for (a, b) in fast.bags.active().iter().zip(literal.bags.active()) {
        assert_eq!(a.stop, b.stop);
        assert_eq!(a.best, b.best);
        assert_eq!(a.alightings, b.alightings);
    }
}

fn compare_scan(
    mut fast: McRaptor<'_>,
    mut full: McRaptor<'_>,
    pat: usize,
    scan: &mut FrequencyScan,
) -> Result<bool, crate::RouteError> {
    let Service::Frequency(templates) = &fast.schedules.tables[pat] else {
        panic!("expected a frequency pattern")
    };
    let before = seed_states(&mut fast, pat);
    assert_eq!(seed_states(&mut full, pat), before);
    let expected = enumerate(&mut full, pat, &before);
    let got = fast.ride_frequencies(pat, templates, &before, scan, &CancelToken::new());
    assert_eq!(got, expected.as_ref().map(|_| ()).map_err(Clone::clone));
    assert_same(&fast, &full);
    expected.map(|n| n > scan.riders.len())
}

fn requests() -> impl Iterator<Item = McRequest> {
    [(0, 249), (1, 250), (7, 499), (11, 500), (1729, i32::MAX)]
        .into_iter()
        .flat_map(|(seed, cap)| {
            [99, 100, 101, 3600].map(|max_trip_s| McRequest {
                max_trip_s,
                ..request(seed, cap)
            })
        })
}

#[test]
fn match_all_vehicles_on_loops_with_dwell_discount_expiry_and_inactive_periods() {
    let graph = graph(include_bytes!(
        "../../../../../../tests/fixtures/headways.zip"
    ));
    let (base, data) = graph.transit_parts().unwrap();
    let mut scan = FrequencyScan::default();
    let mut reduced = false;
    let mut errors = 0;
    for irregular in [true, false] {
        let (layer, pat) = layer_with_loops(base, irregular);
        let allowed = (0..layer.patterns.len())
            .map(|p| p == pat)
            .collect::<Vec<_>>();
        for active in [[true, false], [true, true], [false, true], [false, false]] {
            let schedules = Schedules::new(
                &layer,
                allowed.clone(),
                active.to_vec(),
                &CancelToken::new(),
            )
            .unwrap();
            for (base, transfers) in [(2.50, false), (2.50, true), (4_000_000., false)] {
                let calc = calculator(&layer, base, transfers);
                for req in requests() {
                    let new = |bags| {
                        McRaptor::new(&layer, &data.transfers, &schedules, &req, &calc, bags)
                    };
                    match compare_scan(
                        new(&mut Default::default()),
                        new(&mut Default::default()),
                        pat,
                        &mut scan,
                    ) {
                        Ok(omitted) => {
                            reduced |= omitted
                                && !irregular
                                && req.max_trip_s == 3600
                                && req.max_fare == 500
                        }
                        Err(_) => {
                            assert!(irregular);
                            errors += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(reduced);
    assert!(errors > 0);
}
