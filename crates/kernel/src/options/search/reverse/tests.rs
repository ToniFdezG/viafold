//! The forward solver is the oracle. Probe it without reverse bounds.
use super::super::{Cache, Config, Probe, Search};
use super::*;
use crate::options::{bounds::Bounds, deadline, Criteria};
use crate::{build_from_bytes, BuildOptions};

fn network(bytes: &[u8]) -> crate::Network {
    build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[("line.zip", bytes)],
        &BuildOptions::default(),
    )
    .unwrap()
}

fn run(net: &crate::Network, timing: TimingPolicy) -> Network<'_> {
    let (layer, data) = net.transit_parts().unwrap();
    let config = Config {
        timing,
        max_rides: 3,
        max_t: 7201,
        walk_mms: 1000,
        max_transfer_mm: 1_000_000,
        criteria: Criteria {
            time: true,
            transfers: false,
            walk: false,
            fare: false,
        },
        max_fare: i32::MAX,
    };
    Network::new(
        layer,
        &data.transfers,
        &vec![true; layer.n_patterns()],
        &vec![true; layer.n_services()],
        None,
        config,
        &Cache::default(),
    )
    .unwrap()
}

fn leg(stop: usize, secs: i32) -> StopLeg {
    StopLeg {
        stop: stop as u32,
        secs,
        walk: secs,
    }
}

#[test]
fn reverse_rounds_match_unpruned_clocks_and_steps_on_timetables_and_headways() {
    let cancel = CancelToken::new();
    let mut found = 0;
    for feed in [
        include_bytes!("../../../../../../tests/fixtures/fixture.zip").as_slice(),
        include_bytes!("../../../../../../tests/fixtures/weekday.zip"),
        include_bytes!("../../../../../../tests/fixtures/loop.zip"),
        include_bytes!("../../../../../../tests/fixtures/evidence.zip"),
        include_bytes!("../../../../../../tests/fixtures/interchange.zip"),
        include_bytes!("../../../../../../tests/fixtures/exact_frequency.zip"),
        include_bytes!("../../../../../../tests/fixtures/dense.zip"),
        include_bytes!("../../../../../../tests/fixtures/loop_frequencies.zip"),
        include_bytes!("../../../../../../tests/fixtures/headways.zip"),
        include_bytes!("../../../../../../tests/fixtures/through.zip"),
        include_bytes!("../../../../../../tests/fixtures/split.zip"),
        include_bytes!("../../../../../../tests/fixtures/headway_dwell.zip"),
        include_bytes!("../../../../../../tests/fixtures/frequency_dwell.zip"),
        include_bytes!("../../../../../../tests/fixtures/dense_frequency.zip"),
    ] {
        let graph = network(feed);
        for allow_estimates in [false, true] {
            for slack in [0, 61] {
                let sn = run(
                    &graph,
                    TimingPolicy {
                        allow_estimates,
                        board_slack_s: slack,
                        transfer_slack_s: slack,
                        equal_stops: true,
                        ..TimingPolicy::default()
                    },
                );
                let n = sn.layer.n_stops();
                let unpruned = Bounds::none(n);
                let mut search = Search::default();
                for s in 0..n {
                    for d in 0..n {
                        let access = [leg(s, 7)];
                        let egress = [leg(d, 1)];
                        for end in [29_401, 30_600, 30_601, 31_201] {
                            let start = end - 7200;
                            let hint = sn
                                .departure_hint(&access, &egress, None, start, end, &cancel)
                                .unwrap();
                            let table = sn.departure_table(&egress, start, end, &cancel).unwrap();
                            for direct in [None, Some(0), Some(315), Some(7201)] {
                                let predicted = table
                                    .as_ref()
                                    .and_then(|row| row.hint(&access, direct, start, end, slack));
                                let separate = sn
                                    .departure_hint(&access, &egress, direct, start, end, &cancel)
                                    .unwrap();
                                assert_eq!(predicted, separate);
                            }
                            let actual = deadline::latest(
                                start,
                                end,
                                None,
                                |departure| {
                                    let mut probe = |ceiling| {
                                        let winners = search.run(
                                            &sn,
                                            Probe {
                                                ceiling,
                                                departure,
                                                deadline: Some(end),
                                            },
                                            &access,
                                            &egress,
                                            None,
                                            &unpruned,
                                            &cancel,
                                        );
                                        winners.first().map(|a| {
                                            let mut id = a.label;
                                            let mut steps = Vec::new();
                                            while id != super::super::NONE {
                                                let label = &search.arena[id as usize];
                                                steps.push((label.time, label.stop, label.step));
                                                id = label.back;
                                            }
                                            (departure, departure + a.total, a.walk, a.rides, steps)
                                        })
                                    };
                                    let expected = probe(None);
                                    assert_eq!(probe(table.as_ref()), expected);
                                    Ok(expected)
                                },
                                |result| result.1,
                            )
                            .unwrap()
                            .map(|pair| pair.0);
                            assert_eq!(
                                hint, actual,
                                "{s} to {d}, end {end}, slack {slack}, estimates {allow_estimates}, stops {:?}",sn.layer.stop_ids
                            );
                            found += usize::from(hint.is_some());
                        }
                    }
                }
            }
        }
    }
    assert!(found > 100);
}

#[test]
fn through_services_reach_closed_calls_and_require_only_one_boarding() {
    let token = CancelToken::new();
    for feed in [
        include_bytes!("../../../../../../tests/fixtures/through.zip").as_slice(),
        include_bytes!("../../../../../../tests/fixtures/split.zip"),
    ] {
        let graph = network(feed);
        let mut sn = run(
            &graph,
            TimingPolicy {
                board_slack_s: 0,
                transfer_slack_s: 600,
                ..TimingPolicy::default()
            },
        );
        sn.cfg.max_rides = 1;
        let a = sn
            .layer
            .stop_ids
            .iter()
            .position(|s| s == "line:A")
            .unwrap();
        let b = sn
            .layer
            .stop_ids
            .iter()
            .position(|s| s == "line:B")
            .unwrap();
        let access = [leg(a, 7)];
        let egress = [leg(b, 1)];
        let deadline = 30_601;
        let last = sn
            .departure_hint(&access, &egress, None, 28_000, deadline, &token)
            .unwrap();
        assert_eq!(last, Some(28_913));
        for end in [deadline - 1, deadline, deadline + 1] {
            let table = sn
                .departure_table(&egress, 28_000, end, &token)
                .unwrap()
                .unwrap();
            assert_eq!(
                table.hint(&access, None, 28_000, end, 0),
                (end >= deadline).then_some(28_913)
            );
        }
    }
}

#[test]
fn cancellation_reaches_the_reverse_probe() {
    let graph = network(include_bytes!(
        "../../../../../../tests/fixtures/fixture.zip"
    ));
    let sn = run(&graph, TimingPolicy::default());
    let token = CancelToken::new();
    token.cancel();
    assert!(sn
        .departure_table(&[leg(1, 0)], 28000, 31800, &token)
        .is_err());
    assert!(sn
        .departure_hint(&[leg(0, 0)], &[leg(1, 0)], None, 28000, 31800, &token)
        .is_err());
}
