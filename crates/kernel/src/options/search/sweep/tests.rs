//! Compare the complete winning path with an independent, unpruned
//! pair search. Vary stop subsets, clocks, active services and transfer costs.
use super::super::{Cache, Config, Step};
use super::*;
use crate::options::{Criteria, TimingPolicy};
use crate::{build_from_bytes, BuildOptions};

#[derive(Debug, PartialEq, Eq)]
struct Path {
    total: i32,
    walk: i32,
    rides: u32,
    steps: Vec<(Step, u32, i32)>,
}

fn read(search: &Search, arrival: Arrival) -> Path {
    let mut steps = Vec::new();
    let mut i = arrival.label;
    while i != NONE {
        let l = search.arena[i as usize];
        steps.push((l.step, l.stop, l.time));
        i = l.back;
    }
    Path {
        total: arrival.total,
        walk: arrival.walk,
        rides: arrival.rides,
        steps,
    }
}

fn legs(n: usize, draw: &mut impl FnMut(u32) -> u32) -> Vec<StopLeg> {
    (0..n)
        .filter_map(|s| {
            let secs = if draw(2) == 1 { draw(600) as i32 } else { 0 };
            (draw(3) == 0).then_some(StopLeg {
                stop: s as u32,
                secs,
                walk: secs,
            })
        })
        .collect()
}

#[test]
fn shared_bounds_keep_the_winning_label_on_varied_timetables() {
    check_bounds(false, false);
}

#[test]
fn shared_bounds_preserve_steps_around_mixed_margin_cutoffs() {
    check_bounds(true, false);
}

#[test]
fn walking_ties_match_the_full_frontier_and_direct_walk() {
    check_bounds(true, true);
}

fn check_bounds(vary_zero_margins: bool, prefer_less_walking: bool) {
    let cancel = CancelToken::new();
    let mut seed = 0x5ca11_u32;
    let mut draw = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) % n
    };
    let mut transit = 0;
    let mut certified = 0;
    for feed in [
        include_bytes!("../../../../../../tests/fixtures/fixture.zip").as_slice(),
        include_bytes!("../../../../../../tests/fixtures/through.zip"),
        include_bytes!("../../../../../../tests/fixtures/loop_frequencies.zip"),
        include_bytes!("../../../../../../tests/fixtures/dense.zip"),
        include_bytes!("../../../../../../tests/fixtures/later_inbound.zip"),
        include_bytes!("../../../../../../tests/fixtures/headway_dwell.zip"),
        include_bytes!("../../../../../../tests/fixtures/specific_change.zip"),
        include_bytes!("../../../../../../tests/fixtures/evidence.zip"),
        include_bytes!("../../../../../../tests/fixtures/headways.zip"),
        include_bytes!("../../../../../../tests/fixtures/dense_frequency.zip"),
        include_bytes!("../../../../../../tests/fixtures/frequency_dwell.zip"),
        include_bytes!("../../../../../../tests/fixtures/split.zip"),
        include_bytes!("../../../../../../tests/fixtures/reboard.zip"),
        include_bytes!("../../../../../../tests/fixtures/station_change.zip"),
        include_bytes!("../../../../../../tests/fixtures/interchange.zip"),
    ] {
        let g = build_from_bytes(
            include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
            &[("anonymous", feed)],
            &BuildOptions::default(),
        )
        .unwrap();
        let (layer, data) = g.transit_parts().unwrap();
        let unbounded = Bounds::none(layer.n_stops());
        let mut single = Search::default();
        let mut group = Search::default();
        let cache = Cache::default();
        for i in 0..128 {
            let config = Config {
                timing: TimingPolicy {
                    prefer_less_walking,
                    allow_estimates: draw(2) == 0,
                    equal_stops: draw(2) == 0,
                    full_headway: draw(2) == 0,
                    board_slack_s: if vary_zero_margins && i & 1 == 0 {
                        0
                    } else {
                        draw(121) as u16
                    },
                    transfer_slack_s: if vary_zero_margins && i & 2 == 0 {
                        0
                    } else {
                        draw(181) as u16
                    },
                    slack_after_minimum: draw(2) == 1,
                    ..Default::default()
                },
                max_rides: (draw(3) + 1) as usize,
                max_t: 7201,
                walk_mms: 1000,
                max_transfer_mm: draw(1_000_001) as i32,
                criteria: Criteria {
                    time: true,
                    walk: false,
                    transfers: false,
                    fare: false,
                },
                max_fare: i32::MAX,
            };
            let allowed = (0..layer.n_patterns())
                .map(|_| draw(6) != 0)
                .collect::<Vec<_>>();
            let mut sn = Network::new(
                layer,
                &data.transfers,
                &allowed,
                &vec![true; layer.n_services()],
                None,
                config,
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap();
            let start = 27_000 + draw(2400) as i32;
            let deadline = start + draw(7201) as i32;
            let access = legs(layer.n_stops(), &mut draw);
            let mut all = Vec::new();
            let exits: Vec<_> = (0..4)
                .map(|_| {
                    let v = legs(layer.n_stops(), &mut draw);
                    all.extend_from_slice(&v);
                    v
                })
                .collect();
            let bounds = Bounds::new(&sn, &all);
            let sweep = group.sweep(&sn, start, deadline, &access, &bounds, &cancel);
            for exit in exits {
                let direct = (draw(4) == 0).then(|| draw(3601) as i32);
                let found = sweep.fastest(&exit, direct).map(|a| read(sweep.search, a));
                let arrivals = single.run(
                    &sn,
                    Probe {
                        ceiling: None,
                        departure: start,
                        deadline: Some(deadline),
                    },
                    &access,
                    &exit,
                    direct.map(|s| (s, s)),
                    &unbounded,
                    &cancel,
                );
                let winner = arrivals.first().map(|&a| read(&single, a));
                assert_eq!(found, winner);
                if prefer_less_walking {
                    // Compute the whole transit tradeoff set without
                    // bounds. Direct and one-ride trips both have zero
                    // transfers. Add the direct walk separately to rank
                    // by actual boardings, including zero.
                    let saved = sn.cfg;
                    sn.cfg.timing.prefer_less_walking = false;
                    sn.cfg.criteria.transfers = true;
                    sn.cfg.criteria.walk = true;
                    let alternatives = single.run(
                        &sn,
                        Probe {
                            ceiling: None,
                            departure: start,
                            deadline: Some(deadline),
                        },
                        &access,
                        &exit,
                        None,
                        &unbounded,
                        &cancel,
                    );
                    sn.cfg = saved;
                    let transit = alternatives.iter().map(|a| (a.total, a.rides, a.walk));
                    let walk = direct.filter(|&s| s <= deadline - start).map(|s| (s, 0, s));
                    let best = transit.chain(walk).min();
                    assert_eq!(winner.as_ref().map(|p| (p.total, p.rides, p.walk)), best);
                }
                let table = sn.departure_table(&exit, start, deadline, &cancel).unwrap();
                if let Some(table) = table.as_ref() {
                    let hint = table.hint(
                        &access,
                        direct,
                        start,
                        deadline,
                        sn.cfg.timing.board_slack_s,
                    );
                    let pivot = hint.unwrap_or(deadline);
                    for departure in [start, pivot - 1, pivot, pivot + 1] {
                        if !(start..=deadline).contains(&departure) {
                            continue;
                        }
                        let mut probe = |ceiling, lower: &Bounds| {
                            let arrivals = single.run(
                                &sn,
                                Probe {
                                    ceiling,
                                    departure,
                                    deadline: Some(deadline),
                                },
                                &access,
                                &exit,
                                direct.map(|s| (s, s)),
                                lower,
                                &cancel,
                            );
                            arrivals.first().map(|&a| read(&single, a))
                        };
                        let expected = probe(None, &unbounded);
                        assert_eq!(probe(Some(table), &unbounded), expected);
                        assert_eq!(probe(Some(table), &Bounds::without_rows()), expected);
                        assert_eq!(probe(None, &Bounds::without_rows()), expected);
                    }
                    certified += usize::from(winner.as_ref().is_some_and(|p| p.rides > 0));
                }
                transit += usize::from(winner.is_some_and(|p| p.rides > 0));
            }
        }
    }
    assert!(transit > 0);
    assert!(certified > 0);
}
