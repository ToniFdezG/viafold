//! Reference each stop with a plain list of undominated arrival triples.
use super::super::{Cache, Config, Network, Step};
use super::*;
use crate::options::{bounds::Bounds, Criteria};
use crate::{build_from_bytes, BuildOptions};

fn label(stop: u32, time: i32, rides: u32, walk: i32) -> Label {
    Label {
        stop,
        time,
        rides,
        walk,
        step: Step::Ride {
            pattern: 0,
            trip: 0,
            board_pos: 0,
            alight_pos: 1,
            board_time: 0,
            expected: false,
        },
        back: NONE,
        next: NONE,
        fare: Default::default(),
    }
}

#[test]
fn pareto_chains_keep_all_and_only_live_records() {
    let graph = build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "line",
            include_bytes!("../../../../../../tests/fixtures/fixture.zip"),
        )],
        &BuildOptions::default(),
    )
    .unwrap();
    let (layer, data) = graph.transit_parts().unwrap();
    let n = layer.n_stops();
    let cfg = Config {
        timing: Default::default(),
        max_rides: 8,
        max_t: 7200,
        walk_mms: 1000,
        max_transfer_mm: 1_200_000,
        criteria: Criteria {
            time: true,
            transfers: true,
            walk: true,
            fare: false,
        },
        max_fare: i32::MAX,
    };
    let sn = Network::new(
        layer,
        &data.transfers,
        &vec![true; layer.n_patterns()],
        &vec![true; layer.n_services()],
        None,
        cfg,
        Cache::default().reader(&crate::CancelToken::new()),
    )
    .unwrap();
    let ctx = Ctx {
        ceiling: None,
        net: &sn,
        departure: 0,
        horizon: 7200,
        limit: 7200,
        bounds: &Bounds::none(n),
        group: false,
        walk_ties: false,
    };
    let mut search = Search {
        heads: vec![NONE; n],
        ..Default::default()
    };
    let mut lists = vec![Vec::<u32>::new(); n];
    let mut all = Vec::new();
    let covers = |a: Label, b: Label| a.time <= b.time && a.walk <= b.walk && a.rides <= b.rides;
    let mut seed = 0xddff_u32;
    let mut next = |limit| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) % limit
    };
    for trial in 0..4096 {
        let s = next(n as u32) as usize;
        let mut candidate = label(s as u32, next(256) as i32, 1 + next(8), next(256) as i32);
        if !all.is_empty() {
            candidate.back = next(all.len() as u32);
        }
        let list = &mut lists[s];
        let want = if list.iter().any(|&i| covers(all[i as usize], candidate)) {
            None
        } else {
            list.retain(|&i| !covers(candidate, all[i as usize]));
            let id = all.len() as u32;
            list.push(id);
            all.push(candidate);
            Some(id)
        };
        assert_eq!(search.admit(&ctx, candidate), want, "insertion {trial}");
        let mut cursor = search.heads[s];
        for &expected in list.iter().rev() {
            assert_eq!(cursor, expected);
            cursor = search.arena[cursor as usize].next;
        }
        assert_eq!(cursor, NONE);
    }
    assert!(search.stats.max_bag > 2);
    assert!(all.len() < 4096 && all.len() > lists.iter().map(Vec::len).sum());
    for (i, old) in all.iter().enumerate() {
        let new = search.arena[i];
        assert_eq!(
            (old.time, old.walk, old.rides, old.back),
            (new.time, new.walk, new.rides, new.back)
        );
        assert_eq!(
            search.active(i as u32),
            lists[old.stop as usize].contains(&(i as u32))
        );
    }
}

#[test]
fn round_groups_keep_insertion_order_and_forget_old_stops() {
    let routes = vec![vec![2, 5, 65], vec![8, 64], vec![], vec![0, 5, 63, 130]];
    let mut search = Search {
        marked_at: vec![(0, 0); routes.len()],
        ..Default::default()
    };
    for stop in [3, 0, 3, 1, 1, 3, 0, 2] {
        search.arena.push(label(stop, 0, 1, 0));
    }
    let mut patterns = BitSet::new(131);
    for marked in [&[0, 1, 2, 3, 4, 5, 6][..], &[0, 2, 6, 7], &[], &[1, 5, 7]] {
        search.mark(marked, &routes, &mut patterns);
        let mut expected = Vec::new();
        for (s, ids) in routes.iter().enumerate() {
            let at: Vec<_> = marked
                .iter()
                .copied()
                .filter(|&i| search.arena[i as usize].stop as usize == s)
                .collect();
            assert_eq!(search.marked_by_stop[search.marked_range(s as u32)], at);
            if !at.is_empty() {
                expected.extend_from_slice(ids);
            }
        }
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(
            patterns.ones().map(|p| p as u32).collect::<Vec<_>>(),
            expected
        );
    }
}
