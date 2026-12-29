use super::super::{Cache, Config, Network, Probe, Search, StopLeg};
use super::*;
use crate::options::{bounds::Bounds, Criteria, TimingPolicy};
use crate::transit::layer::FrequencyEntry;
use crate::transit::{events::EventTimes, layer::TransitLayer};
use crate::CancelToken;
use crate::{build_from_bytes, BuildOptions};

fn pattern() -> Pattern {
    let network = build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "service.zip",
            include_bytes!("../../../../../../tests/fixtures/headways.zip"),
        )],
        &BuildOptions::default(),
    )
    .unwrap();
    let mut p = network
        .transit_parts()
        .unwrap()
        .0
        .patterns
        .iter()
        .find(|p| p.has_frequencies)
        .unwrap()
        .clone();
    let seed = p.trips.iter().find(|t| t.is_frequency()).unwrap().clone();
    p.trips.clear();
    // Non-monotone input order, a partial last block, one very long
    // overlap and separate intervals. The first service starts before
    // midnight on the previous date. The last starts after midnight.
    let count = 4 * BLOCK + 3;
    for i in 0..count {
        let mut t = seed.clone();
        let slot = (i * (count - 1)) % count;
        let start = (slot as i32 - 7) * 1800;
        let f = FrequencyEntry {
            start,
            end: start + 75,
            headway: 15,
            exact: i % 2 == 0,
        };
        t.frequencies = vec![
            FrequencyEntry {
                start: start + 300,
                end: start + 360,
                ..f
            },
            f,
        ];
        if slot == 1 {
            t.frequencies[0].end = 65_536;
        }
        p.trips.push(t);
    }
    p
}

#[test]
fn four_byte_bounds_keep_every_second_at_clipping_and_bucket_edges() {
    let mut pat = pattern();
    let clock = pat.trips[0].clock(0, true, false);
    let last = pat.stops.len() - 1;
    let mut ids = (0..pat.trips.len() as u32).collect::<Vec<_>>();
    let mut changed = false;
    for start in [
        i32::MIN + 120_000,
        -262_150,
        -86_400,
        -3,
        0,
        86_400,
        172_799,
        262_128,
        i32::MAX - 120_000,
    ] {
        for (i, t) in pat.trips.iter_mut().enumerate() {
            let at = start + (i as i32 * 7) - clock;
            t.frequencies = vec![FrequencyEntry {
                start: at,
                end: at + 10,
                headway: 3,
                exact: i % 2 == 0,
            }];
        }
        ids.reverse();
        let index = Periods::new(&pat, &mut ids, false);
        assert_eq!(index.payload(), 4 * ids.len().div_ceil(BLOCK));
        for &id in &ids {
            let t = &pat.trips[id as usize];
            let lo = t.frequencies[0].start + t.clock(0, true, false);
            let hi = t.frequencies[0].end + t.clock(last, true, false);
            for q in [lo - 1, lo, lo + 1, hi - 1, hi, hi + 1] {
                let candidates = index.candidates(&ids, q, q + 1);
                if (lo..=hi).contains(&q) {
                    assert!(candidates.contains(&id));
                }
                changed |= candidates.len() < ids.len();
            }
        }
    }
    assert!(changed);
}

#[test]
fn short_patterns_use_the_original_slice_without_extra_storage() {
    let pat = pattern();
    for n in [0, 1, BLOCK] {
        let mut ids = (0..n as u32).collect::<Vec<_>>();
        let orig = ids.clone();
        let periods = Periods::new(&pat, &mut ids, false);
        assert_eq!(periods.payload(), 0);
        assert_eq!(periods.candidates(&ids, 0, 60), &orig);
    }
}

#[test]
fn spans_only_skip_blocks_disjoint_from_the_boarding_window() {
    let pat = pattern();
    for equal in [true, false] {
        let mut ids = (0..pat.trips.len() as u32).collect::<Vec<_>>();
        let periods = Periods::new(&pat, &mut ids, equal);
        assert_eq!(
            periods.payload(),
            ids.len().div_ceil(BLOCK) * size_of::<Span>()
        );
        assert!(periods.candidates(&ids, i32::MIN, -20_000).is_empty());
        assert!(periods.candidates(&ids, 180_000, i32::MAX).is_empty());
        assert!(periods.candidates(&ids, 300, 300).is_empty());
        assert!(periods.candidates(&ids, 16_000, 20_000).len() < ids.len());
        assert!(periods.candidates(&ids, 76_000, 87_000).len() < ids.len());

        for &id in &ids {
            let t = &pat.trips[id as usize];
            for pos in 0..pat.stops.len() {
                let offset = t.clock(pos, true, equal);
                for f in &t.frequencies {
                    for instant in [f.start + offset, f.end + offset] {
                        // Include the first second, and the final one that
                        // the default half-headway model could still use.
                        let range = periods.candidates(&ids, instant, instant + 1);
                        assert!(range.contains(&id));
                    }
                }
            }
        }
    }
}

fn mixed_service() -> (crate::Network, TransitLayer) {
    let graph = build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "line",
            include_bytes!("../../../../../../tests/fixtures/loop.zip"),
        )],
        &Default::default(),
    )
    .unwrap();
    let (base, _) = graph.transit_parts().unwrap();
    let mut layer = base.clone();
    let pattern = &mut layer.patterns[0];
    assert_eq!(pattern.stops.len(), 4);
    let source = pattern.trips[0].clone();
    pattern.trips.clear();
    pattern.has_frequencies = true;
    pattern.has_schedules = true;
    layer.has_frequencies = true;
    // Unsorted trips, several periods, a block crossing, a slow
    // vehicle followed by a faster one and an exact arrival tie.
    for slot in (0..5 * BLOCK + 3).rev() {
        let mut t = source.clone();
        let start = 28800 + slot as i32 * 8;
        let delta = if slot % 4 == 0 { 0 } else { 10 };
        let travel = match slot {
            0 => 260,
            16 => 132,
            17 => 123,
            _ => 312,
        };
        let mid = 80 + (slot as i32 * 17) % 40;
        t.times = EventTimes::new(
            vec![delta - 5, delta + mid, delta + travel, delta + 410],
            vec![delta, delta + mid + 1, delta + travel + 15, delta + 420],
        );
        if slot % 3 == 2 {
            t.evidence = vec![0, 1, 0, 0].into();
        }
        t.frequencies = vec![
            FrequencyEntry {
                start: start + 1500 - delta,
                end: start + 1530 - delta,
                headway: 9,
                exact: false,
            },
            FrequencyEntry {
                start: start - delta,
                end: start + 45 - delta,
                headway: 7,
                exact: slot % 4 != 3,
            },
        ];
        pattern.trips.push(t);
    }
    let mut scheduled = source;
    scheduled.times = EventTimes::new(
        vec![30_000, 30_123, 30_240, 30_600],
        vec![30_000, 30_123, 30_240, 30_600],
    );
    scheduled.frequencies.clear();
    pattern.trips.push(scheduled);
    (graph, layer)
}

fn config(timing: TimingPolicy) -> Config {
    Config {
        timing,
        max_rides: 2,
        max_t: 3600,
        walk_mms: 1000,
        max_transfer_mm: 0,
        criteria: Criteria {
            time: true,
            ..Default::default()
        },
        max_fare: i32::MAX,
    }
}

fn connect<'a>(graph: &'a crate::Network, layer: &'a TransitLayer, cfg: Config) -> Network<'a> {
    let (_, data) = graph.transit_parts().unwrap();
    Network::new(
        layer,
        &data.transfers,
        &vec![true; layer.n_patterns()],
        &vec![true; layer.n_services()],
        None,
        cfg,
        Cache::default().reader(&crate::CancelToken::new()),
    )
    .unwrap()
}

fn leg(stop: u32, secs: i32) -> StopLeg {
    StopLeg {
        stop,
        secs,
        walk: secs,
    }
}

#[test]
fn include_the_last_door_to_door_second_with_a_positive_egress() {
    let (graph, layer) = mixed_service();
    let stops = &layer.patterns[0].stops;
    let access = [leg(stops[0], 0)];
    let cancel = CancelToken::new();
    // The first vehicle boards at 08:00 and takes 80 seconds to
    // the next stop. No intermediate stop may use the last second,
    // but walking to the door may use it.
    for slack in [0, 7, 61] {
        let departure = 28_800 - i32::from(slack);
        for walk in [0, 1, 13] {
            let egress = [leg(stops[1], walk)];
            let total = i32::from(slack) + 80 + walk;
            for delta in [-1, 0, 1] {
                let mut cfg = config(TimingPolicy {
                    board_slack_s: slack,
                    transfer_slack_s: slack,
                    ..Default::default()
                });
                cfg.max_t = total + delta;
                let net = connect(&graph, &layer, cfg);
                let bounds = Bounds::new(&net, &egress);
                let probe = Probe {
                    departure,
                    deadline: None,
                    ceiling: None,
                };
                let query = |b: &Bounds| {
                    Search::default()
                        .run(&net, probe, &access, &egress, None, b, &cancel)
                        .first()
                        .map(|r| r.total)
                };
                let expected = (delta > 0 || (delta == 0 && walk > 0)).then_some(total);
                assert_eq!(query(&Bounds::none(layer.n_stops())), expected);
                assert_eq!(query(&bounds), expected, "{slack} {walk} {delta}");
            }
        }
    }
}

#[test]
fn fastest_later_vehicle_and_equal_arrivals_match_unindexed_scans() {
    let (graph, layer) = mixed_service();
    let mut matched = 0;
    for allow_estimates in [false, true] {
        for equal_stops in [false, true] {
            for full_headway in [false, true] {
                let cfg = config(TimingPolicy {
                    allow_estimates,
                    equal_stops,
                    full_headway,
                    board_slack_s: 0,
                    ..Default::default()
                });
                let build = || connect(&graph, &layer, cfg);
                let fast = build();
                assert!(fast.graph.is_some());
                let mut full = build();
                let run = std::sync::Arc::make_mut(&mut full.runs)[0]
                    .as_mut()
                    .unwrap();
                run.periods = Periods::default();
                run.freq.sort_unstable();
                let mut plain = build();
                plain.graph = None;
                plain.runs = full.runs.clone();
                let stops = &layer.patterns[0].stops;
                for (i, &from) in stops.iter().enumerate() {
                    for &to in &stops[i + 1..] {
                        matched += compare_pair(&fast, &full, &plain, from, to);
                    }
                }
            }
        }
    }
    assert!(matched > 200);
}

// The unindexed timetable retains the reverse clock proof. The
// third network also disables the proof to force full forward replay.
fn compare_pair(fast: &Network, full: &Network, plain: &Network, from: u32, to: u32) -> usize {
    let access = [leg(from, 0)];
    let egress = [leg(to, 0)];
    let bounds = Bounds::new(fast, &egress);
    let mut matched = 0;
    let token = CancelToken::new();
    let none = Bounds::none(plain.layer.n_stops());
    let mut a = Search::default();
    let mut b = Search::default();
    for start in [
        28799, 28800, 28801, 28927, 28928, 28929, 28935, 28936, 28937, 29442, 30199, 30300, 30659,
    ] {
        let end = start + 2400;
        let hint = |net: &Network| {
            net.departure_hint(&access, &egress, None, start, end, &token)
                .unwrap()
        };
        let latest = hint(full);
        assert_eq!(hint(fast), latest);
        let table = fast.departure_table(&egress, start, end, &token).unwrap();
        for dep in std::iter::once(start)
            .chain(latest.into_iter().flat_map(|x| [x - 1, x, x + 1]))
            .filter(|&x| x >= start && x <= end)
        {
            let query = |engine: &Network, search: &mut Search, ceiling, limits: &Bounds| {
                let result = search.run(
                    engine,
                    Probe {
                        departure: dep,
                        deadline: Some(end),
                        ceiling,
                    },
                    &access,
                    &egress,
                    None,
                    limits,
                    &token,
                );
                result
                    .into_iter()
                    .map(|r| {
                        let mut at = r.label;
                        let mut steps = Vec::new();
                        while at != super::super::NONE {
                            let label = &search.arena[at as usize];
                            steps.push((label.time, label.stop, label.step));
                            at = label.back;
                        }
                        (r.total, r.walk, r.rides, steps)
                    })
                    .collect::<Vec<_>>()
            };
            let expected = query(plain, &mut a, None, &none);
            assert_eq!(query(fast, &mut b, None, &bounds), expected);
            assert_eq!(
                query(fast, &mut b, table.as_ref(), &Bounds::without_rows()),
                expected
            );
            matched += usize::from(!expected.is_empty());
        }
    }
    matched
}
