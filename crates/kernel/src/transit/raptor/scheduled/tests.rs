//! Exercise the scheduled scan before transfer propagation or percentile reduction.

use super::*;
use crate::transit::events::EventTimes;
use crate::transit::raptor::{Filtered, RaptorRequest, UNREACHED};
use crate::{build_from_bytes, BuildOptions};

// Each run gives its service, arrival and departure at the first stop,
// then clocks at the two remaining calls. Keep the fixture's real indexes.
fn check_round(runs: &[(u32, i32, i32, i32, i32)], check: impl FnOnce(&Worker<'_>, [usize; 3])) {
    let net = build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "line.zip",
            include_bytes!("../../../../../../tests/fixtures/evidence.zip"),
        )],
        &BuildOptions::default(),
    )
    .unwrap();
    let (base, data) = net.transit_parts().unwrap();
    let mut layer = base.clone();
    let mut allowed = vec![false; layer.patterns.len()];
    let (id, pattern) = layer
        .patterns
        .iter_mut()
        .enumerate()
        .find(|(_, p)| p.stops.len() == 3 && p.pickups[0] && p.pickups[1] && p.dropoffs[2])
        .unwrap();
    allowed[id] = true;
    let stops: [u32; 3] = pattern.stops.as_ref().try_into().unwrap();
    let template = pattern.trips[0].clone();
    pattern.trips.clear();
    for &(service, arrival, departure, middle, finish) in runs {
        let mut trip = template.clone();
        trip.service = service;
        trip.times = EventTimes::new(
            vec![arrival, middle, finish],
            vec![departure, middle, finish],
        );
        pattern.trips.push(trip);
    }
    let filtered = Filtered::new(
        &layer,
        &[true, false],
        &allowed,
        &crate::CancelToken::default(),
    )
    .unwrap();
    let req = RaptorRequest {
        from_time: 800,
        time_window: 1,
        max_rides: 1,
        max_duration: 3600,
        walk_mms: 1000,
        max_walk_min: 5,
        monte_carlo_draws: 1,
        seed: Some(0),
        origin: (0.0, 0.0),
    };
    let worker = Worker {
        layer: &layer,
        transfers: &data.transfers,
        filtered: &filtered,
        req: &req,
        n_stops: layer.n_stops(),
    };
    check(&worker, stops.map(|s| s as usize));
}

fn scan<const PATHS: bool>(worker: &Worker<'_>, access: &[(usize, i32)]) -> State<PATHS> {
    let mut initial = State::new(worker.n_stops, 3600, 800);
    for &(stop, ready) in access {
        initial.set_time_at_stop(stop, ready - MINIMUM_BOARD_WAIT_SEC, -1, -1, -1, true);
    }
    let next = initial.copy();
    let mut states = [initial, next];
    worker.scheduled_round(&mut states, 1);
    let [_, result] = states;
    result
}

#[test]
fn selection_preserves_the_first_boardable_trip_and_its_dwell() {
    // Tied departures have different arrival clocks. The disabled
    // service lies between active trips in storage order.
    let mut runs = [
        (0, 900, 930, 1020, 1100),
        (1, 960, 960, 1010, 1030),
        (0, 995, 1000, 1070, 1300),
        (0, 1000, 1000, 1100, 1400),
        (0, 1190, 1200, 1300, 1500),
    ];
    for out_of_order in [false, true] {
        if out_of_order {
            runs.swap(0, 4);
        }
        check_round(&runs, |worker, [start, _, end]| {
            for threshold in [930, 960, 1000, 1200] {
                for ready in [threshold - 1, threshold, threshold + 1] {
                    let vehicle = runs
                        .iter()
                        .filter(|&&(s, _, dep, _, _)| s == 0 && dep > ready)
                        .min_by_key(|&&(_, _, dep, _, _)| dep);
                    let result = scan::<true>(worker, &[(start, ready)]);
                    assert_eq!(
                        (result.prev_board[end], result.best_nt[end]),
                        vehicle.map_or((-1, UNREACHED), |&(_, _, dep, _, arr)| (dep, arr)),
                        "ready {ready}, out of order {out_of_order}"
                    );
                    assert_eq!(
                        scan::<false>(worker, &[(start, ready)]).best_nt,
                        result.best_nt
                    );
                }
            }
        });
    }
}

#[test]
fn an_earlier_run_or_shorter_access_can_change_the_boarding_stop() {
    let mut runs = [(0, 900, 900, 1050, 1200), (0, 990, 1000, 1100, 1300)];
    for swap in [false, true] {
        if swap {
            runs.swap(0, 1);
        }
        check_round(&runs, |worker, [start, middle, end]| {
            for (ready, board, time, final_time) in [
                (1049, middle, 1050, 1200),
                (1050, start, 1000, 1300),
                (1051, start, 1000, 1300),
                (1100, start, 1000, 1300),
            ] {
                let access = [(start, 950), (middle, ready)];
                let result = scan::<true>(worker, &access);
                assert_eq!(
                    (
                        result.prev_stop[end],
                        result.prev_board[end],
                        result.best_nt[end]
                    ),
                    (board as i32, time, final_time)
                );
                assert_eq!(scan::<false>(worker, &access).best_nt, result.best_nt);
            }
        });
    }
    check_round(&runs[..1], |worker, [start, middle, end]| {
        for (ready, board) in [(949, middle), (950, start), (951, start)] {
            let access = [(start, 950), (middle, ready)];
            let result = scan::<true>(worker, &access);
            assert_eq!(result.prev_stop[end], board as i32);
            assert_eq!(result.best_nt[end], 1300);
            assert_eq!(scan::<false>(worker, &access).best_nt, result.best_nt);
        }
    });
}

const CROSSING: [(u32, i32, i32, i32, i32); 4] = [
    (0, 900, 930, 1140, 1390),
    (1, 960, 960, 1095, 1210),
    (0, 970, 980, 1100, 1410),
    (0, 980, 980, 1100, 1220),
];

#[test]
fn overtaking_at_the_second_stop_can_switch_to_a_later_run() {
    // At the first call the trips are in order. At the second call two
    // of them pass the boarded trip and tie. Their last arrivals differ.
    check_round(&CROSSING, |worker, [start, middle, end]| {
        for (ready, board, time, final_time) in [
            (1099, middle, 1100, 1410),
            (1100, start, 930, 1390),
            (1101, start, 930, 1390),
            (1139, start, 930, 1390),
            (1140, start, 930, 1390),
            (1141, start, 930, 1390),
        ] {
            let access = [(start, 929), (middle, ready)];
            let result = scan::<true>(worker, &access);
            assert_eq!(
                (
                    result.prev_stop[end],
                    result.prev_board[end],
                    result.best_nt[end]
                ),
                (board as i32, time, final_time)
            );
            assert_eq!(scan::<false>(worker, &access).best_nt, result.best_nt);
        }
    });
}

#[test]
fn exclude_the_unreached_sentinel_in_both_departure_orders() {
    let mut runs = [(0, 900, 950, 1000, 1050), (0, 950, i32::MAX, 1100, 1150)];
    for swap in [false, true] {
        if swap {
            runs.swap(0, 1);
        }
        check_round(&runs, |worker, [start, _, end]| {
            for (ready, expected) in [(949, 1050), (950, UNREACHED), (951, UNREACHED)] {
                assert_eq!(
                    scan::<true>(worker, &[(start, ready)]).best_nt[end],
                    expected
                );
            }
        });
    }
}

#[test]
fn competing_service_masks_and_route_filters_keep_their_own_ranks() {
    check_round(&CROSSING, |original, [_, middle, end]| {
        let access = [(middle, 1094)];
        let pinned = || scan::<true>(original, &access).best_nt[end];
        assert_eq!(pinned(), 1410);
        let included: Vec<_> = original
            .filtered
            .patterns
            .iter()
            .map(Option::is_some)
            .collect();
        let excluded = vec![false; included.len()];
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for id in 0..8 {
                let masks = [&included[..], &excluded[..]];
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    for i in 0..24 {
                        let k = (i + id) % 8;
                        let active = [k & 1 != 0, k & 2 != 0];
                        let filtered = Filtered::new(
                            original.layer,
                            &active,
                            masks[k / 4],
                            &crate::CancelToken::default(),
                        )
                        .unwrap();
                        let worker = Worker {
                            filtered: &filtered,
                            ..*original
                        };
                        let expected = CROSSING
                            .iter()
                            .filter(|&&(s, _, _, dep, _)| k < 4 && active[s as usize] && dep > 1094)
                            .min_by_key(|&&(_, _, _, dep, _)| dep)
                            .map_or(UNREACHED, |&(_, _, _, _, arr)| arr);
                        assert_eq!(scan::<false>(&worker, &access).best_nt[end], expected);
                    }
                });
            }
        });
        assert_eq!(pinned(), 1410);
    });
}
