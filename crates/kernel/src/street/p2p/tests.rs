//! A cheap station passage can lie in the opposite direction from the destination.
use super::{Mode, Req, Router, Split};
use crate::street::{
    build::build_adjacency,
    flags::{ALLOWS_PEDESTRIAN, LINKABLE},
    parkride::{add_link_pair, add_vertex_fixed, station_pair},
    StreetNetwork,
};
use crate::CancelToken;

fn passage() -> (StreetNetwork, Split, Split) {
    // At 1 m/s the surface path costs 111 s. Backtrack 10 m to an
    // entrance and take an 80 s moving walkway to reach the exit sooner.
    let mut net = StreetNetwork::default();
    let mut vertex = |x| add_vertex_fixed(&mut net, 0, x);
    let start = vertex(0);
    let end = vertex(10_000);
    let tip = vertex(10_100);
    let west = vertex(-900);
    let entry = vertex(-900);
    let exit = vertex(10_000);
    let mut surface = |u, v, mm| {
        let edge = net.n_edges() as u32;
        add_link_pair(&mut net, u, v, mm, i64::from(edge) + 1);
        net.edge_flags[edge as usize..edge as usize + 2].fill(ALLOWS_PEDESTRIAN | LINKABLE);
        Split {
            edge,
            vertex0: u,
            vertex1: v,
            distance0_mm: 0,
            distance1_mm: mm,
            distance_to_edge_mm: 0,
            seg: 0,
            fixed_lat: 0,
            fixed_lon: net.v_lon[u as usize],
        }
    };
    let from = surface(start, end, 111_100);
    let to = surface(end, tip, 1_110);
    surface(start, west, 10_000);
    add_link_pair(&mut net, west, entry, 1, -1);
    add_link_pair(&mut net, exit, end, 1, -2);
    station_pair(&mut net, entry, exit, 121_100, 80, false, (0, false));
    build_adjacency(&mut net);
    (net, from, to)
}

fn seconds(
    net: &StreetNetwork,
    from: Split,
    to: Split,
    turns: bool,
    target: bool,
    limit: i32,
) -> Option<i32> {
    let mut req = Req::new(3.6, 15., 4);
    req.walk_intersections = turns;
    let mut router = Router::new(net, Mode::Walk, req, false);
    router.time_limit = limit + 1;
    router.set_origin_split(from);
    if target {
        router.set_destination(to);
    }
    router.route(&CancelToken::new());
    let last = router.final_state(&to)?;
    let dur = router.states[last as usize].dur;
    (dur <= limit).then_some(dur)
}

#[test]
fn station_passage_behind_the_origin_can_win_a_direct_walk() {
    let (net, from, to) = passage();
    for (turns, expected) in [(false, 92), (true, 91)] {
        for limit in [180, expected - 1, expected, expected + 1] {
            let full = seconds(&net, from, to, turns, false, limit);
            assert_eq!(full, (expected <= limit).then_some(expected));
            assert_eq!(
                seconds(&net, from, to, turns, true, limit),
                full,
                "turns={turns} limit={limit}"
            );
        }
        let full = seconds(&net, to, from, turns, false, 180);
        assert!(full.is_some_and(|s| s >= 111));
        assert_eq!(seconds(&net, to, from, turns, true, 180), full);
    }
}

fn arrival(
    net: &StreetNetwork,
    mode: Mode,
    req: Req,
    from: Split,
    to: Split,
    limit: i32,
    prune: bool,
) -> Option<i64> {
    let mut r = Router::new(net, mode, req, false);
    r.time_limit = limit + 1;
    r.set_origin_split(from);
    if prune {
        r.set_destination(to);
    }
    r.route(&CancelToken::new());
    let last = r.final_state(&to)?;
    let end = &r.states[last as usize];
    if end.dur > limit {
        return None;
    }
    let time = end.millis();
    // Replay the actual consecutive edges, including each link rule.
    let mut id = end.back;
    while r.states[id as usize].back != super::NONE {
        let s = r.states[id as usize].clone();
        let before = r.states[s.back as usize].clone();
        let replay = r
            .traverse_with(&before, s.back, s.back_edge as usize, r.req.lts)
            .unwrap();
        assert_eq!(s, replay);
        id = s.back;
    }
    Some(time)
}

fn street_points(net: &StreetNetwork) -> Vec<Split> {
    use crate::street::flags::ALLOWS_BIKE;
    net.pair_length_mm
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let mask = LINKABLE | ALLOWS_PEDESTRIAN | ALLOWS_BIKE;
            net.edge_flags[2 * i] & net.edge_flags[2 * i + 1] & mask == mask
        })
        .take(24)
        .map(|(i, &mm)| {
            let a = net.pair_from[i];
            let b = net.pair_to[i];
            let mix = |values: &[i32]| {
                ((2 * i64::from(values[a as usize]) + i64::from(values[b as usize])) / 3) as i32
            };
            Split {
                edge: 2 * i as u32,
                vertex0: a,
                vertex1: b,
                distance0_mm: mm / 3,
                distance1_mm: mm - mm / 3,
                distance_to_edge_mm: (i % 4) as i32 * 789,
                seg: 0,
                fixed_lat: mix(&net.v_lat),
                fixed_lon: mix(&net.v_lon),
            }
        })
        .collect()
}

#[test]
fn directed_search_matches_unpruned_edges_for_walks_bikes_and_slopes() {
    use crate::street::flags::{ALLOWS_BIKE, BIKE_LTS_4};
    let mut net = StreetNetwork::default();
    for i in 0..28 {
        add_vertex_fixed(&mut net, (i / 7 - 2) * 7001, (i % 7 - 3) * 10001);
    }
    let allowed = LINKABLE | ALLOWS_PEDESTRIAN | ALLOWS_BIKE;
    for v in 0..28 {
        for (u, len) in [(v + 1, 112_000), (v + 7, 80_000)] {
            if u >= 28 || (u == v + 1 && v % 7 == 6) {
                continue;
            }
            let edge = net.n_edges();
            add_link_pair(&mut net, v, u, len, edge as i64 + 1);
            net.edge_flags[edge] = if v % 3 == 0 {
                allowed | BIKE_LTS_4
            } else {
                allowed
            };
            net.edge_flags[edge + 1] = if u % 11 == 0 {
                ALLOWS_PEDESTRIAN
            } else {
                allowed
            };
        }
    }
    // A non-stop may be joined by two links. A search must retain
    // a later unrestricted arrival before allowing the second link.
    add_link_pair(&mut net, 0, 10, 1, -1);
    add_link_pair(&mut net, 10, 27, 1, -2);
    add_link_pair(&mut net, 9, 13, 0, -3);
    station_pair(&mut net, 19, 3, 601_000, 20, false, (0, false));
    build_adjacency(&mut net);
    let points = street_points(&net);
    assert_eq!(points.len(), 24);
    let mut reached = 0;
    for slopes in [false, true] {
        if slopes {
            net.forget_kept();
            net.edge_slope = (0..net.n_edges())
                .map(|i| if i % 3 == 0 { -0.67 } else { 0.25 })
                .collect();
        }
        for (mode, turns, walk, bike, lts) in [
            (Mode::Walk, false, 3.6, 15., 4),
            (Mode::Walk, true, 4.7, 15., 2),
            (Mode::Bicycle, false, 3.6, 18., 2),
            (Mode::Bicycle, false, 6.1, 2.4, 1),
        ] {
            let mut req = Req::new(walk, bike, lts);
            req.walk_intersections = turns;
            for (i, &from) in points.iter().enumerate() {
                for j in [1, 5, 11, 17, 23] {
                    let to = points[(i + j) % points.len()];
                    let full = arrival(&net, mode, req, from, to, 1000, false);
                    if let Some(ms) = full {
                        reached += 1;
                        let s = ((ms + 999) / 1000) as i32;
                        for limit in [s - 1, s, s + 1, 1000] {
                            let expected = (limit >= s).then_some(ms);
                            let actual = arrival(&net, mode, req, from, to, limit, true);
                            assert_eq!(
                                actual,
                                expected,
                                "mode={mode:?}, slopes={slopes}, turns={turns}, i={i}, j={j}, limit={limit}"
                            );
                        }
                    } else {
                        assert!(arrival(&net, mode, req, from, to, 1000, true).is_none());
                    }
                }
            }
        }
    }
    assert!(reached > 850);
}

/// The destination is a split as in a transfer geometry search.
/// Both prefixes use the same last edge, but the quick indoor detour
/// spends the distance needed to reach the final street.
#[test]
fn keep_a_slower_prefix_and_charge_the_final_part_of_a_transfer() {
    let mut net = StreetNetwork::default();
    for x in 0..5 {
        add_vertex_fixed(&mut net, 0, x * 2_000);
    }
    station_pair(&mut net, 0, 1, 90_000, 1, false, (0, false));
    for (a, b, len) in [
        (0, 1, 30_000),
        (1, 2, 10_000),
        (2, 3, 30_000),
        (3, 4, 50_000),
    ] {
        let e = net.n_edges();
        add_link_pair(&mut net, a, b, len, e as i64 + 1);
        net.edge_flags[e] = ALLOWS_PEDESTRIAN | LINKABLE;
        net.edge_flags[e + 1] = ALLOWS_PEDESTRIAN | LINKABLE;
    }
    build_adjacency(&mut net);
    let arrive = |cap| {
        let d = Split {
            edge: 8,
            vertex0: 3,
            vertex1: 4,
            distance0_mm: 9_001,
            distance1_mm: 40_999,
            distance_to_edge_mm: 0,
            seg: 0,
            fixed_lat: 0,
            fixed_lon: 6_360,
        };
        let mut r = Router::new(&net, Mode::Walk, Req::new(3.6, 15., 4), false);
        r.distance_limit_m = cap;
        r.set_origin_vertex(0);
        r.set_destination(d);
        r.route(&CancelToken::new());
        let index = r.final_state(&d)?;
        let s = &r.states[index as usize];
        Some((s.dist, s.dur))
    };
    assert_eq!(arrive(100), Some((79_001, 79)));
    assert_eq!(arrive(79), None);
    assert_eq!(arrive(80), Some((79_001, 79)));
    assert_eq!(arrive(139), Some((79_001, 79)));
    assert_eq!(arrive(140), Some((139_001, 50)));
}

#[test]
fn direct_search_shares_only_a_complete_bound_and_rebuilds_after_edits() {
    let (graph, from, to) = passage();
    let mut r = Router::new(&graph, Mode::Walk, Req::new(3.6, 15., 4), false);
    r.set_origin_split(from);
    r.set_destination(to);
    let cancel = CancelToken::new();
    cancel.cancel();
    r.route(&cancel);
    assert!(graph.plane.get().is_none());
    std::thread::scope(|scope| {
        for turns in [false, true, false, true] {
            let net = &graph;
            scope.spawn(move || {
                assert_eq!(
                    seconds(net, from, to, turns, true, 180),
                    Some(if turns { 91 } else { 92 })
                )
            });
        }
    });
    let bound = graph.plane.get().unwrap().as_ref().unwrap();
    let mut copy = graph.clone();
    copy.forget_kept();
    assert!(copy.plane.get().is_none());
    assert_eq!(seconds(&copy, from, to, false, true, 180), Some(92));
    assert!(!std::sync::Arc::ptr_eq(
        bound,
        copy.plane.get().unwrap().as_ref().unwrap()
    ));
}

#[test]
fn timed_walk_pays_no_partial_street_at_the_final_vertex() {
    use crate::street::link::{find_split, EdgeIndex};
    let mut net = StreetNetwork::default();
    let a = add_vertex_fixed(&mut net, 0, -127);
    let b = add_vertex_fixed(&mut net, 0, 0);
    let c = add_vertex_fixed(&mut net, 0, 989);
    for (i, u, v, mm) in [(0, a, b, 1_421), (1, b, c, 10_995)] {
        add_link_pair(&mut net, u, v, mm, i + 1);
        net.edge_flags[2 * i as usize..].fill(ALLOWS_PEDESTRIAN | LINKABLE);
    }
    // A landing at C forces a search along B-C. At B the two-way
    // A-B projection wins, leaving 10 mm of planar rounding at its end.
    net.edge_flags[3] &= !ALLOWS_PEDESTRIAN;
    build_adjacency(&mut net);
    net.index = EdgeIndex::build(&net);
    let at = |lon| find_split(&net, 0., lon, Mode::Walk, &mut vec![]).unwrap();
    let mut from = at(0.);
    let to = at(989. / 1e7);
    assert_eq!(
        (from.edge, from.distance0_mm, from.distance1_mm),
        (0, 1_411, 10)
    );
    assert_eq!(to.landing(&net), Some(3));
    let mut req = Req::new(3.6, 15., 4);
    req.walk_intersections = true;
    for prune in [false, true] {
        assert_eq!(
            arrival(&net, Mode::Walk, req, from, to, 12, prune),
            Some(10_995)
        );
        for limit in [10, 11, 12] {
            assert_eq!(
                seconds(&net, from, to, true, prune, limit),
                (limit >= 11).then_some(11)
            );
        }
    }

    // Only the residual on the street vanishes. The 12 mm connector
    // puts the journey back over 11 seconds, even at the same vertex.
    from.distance_to_edge_mm = 12;
    assert_eq!(
        arrival(&net, Mode::Walk, req, from, to, 12, true),
        Some(11_007)
    );
    let mut reverse = Router::new(&net, Mode::Walk, req, true);
    assert!(reverse.set_egress_origin(from));
    let seed = reverse
        .states
        .iter()
        .find(|state| state.vertex == b)
        .unwrap();
    assert_eq!((seed.millis(), seed.dist), (12, 12));
    let mut forward = Router::new(&net, Mode::Walk, req, false);
    forward.set_origin_split(at(-127. / 1e7));
    forward.route(&CancelToken::new());
    let last = forward.final_state(&from).unwrap();
    assert_eq!(forward.states[last as usize].millis(), 1_433);
}

#[test]
fn a_timed_same_edge_walk_uses_the_stored_length_at_the_true_end_only() {
    let (mut net, mut start, _) = passage();
    let mut end = start;
    let first = start.vertex0 as usize;
    let last = end.vertex1 as usize;
    net.pair_length_mm[0] = 111_005;
    start.distance1_mm = 111_005;
    end.distance0_mm = 110_995;
    end.distance1_mm = 10;
    end.fixed_lon = net.v_lon[last];
    let seconds = |net: &StreetNetwork, end: &Split, timed| {
        let mut req = Req::new(3.6, 15., 4);
        req.walk_intersections = timed;
        let walk = Router::new(net, Mode::Walk, req, false);
        walk.along_segment(&start, end).unwrap().dur
    };
    assert_eq!(seconds(&net, &end, false), 110);
    assert_eq!(seconds(&net, &end, true), 112);
    end.fixed_lon -= 1;
    assert_eq!(seconds(&net, &end, true), 111);
    end.fixed_lon += 1;
    // A way visits the final coordinates, goes elsewhere and returns.
    // The earlier projection keeps the cost of the remaining excursion.
    net.geom
        .edit()
        .extend([(0, net.v_lon[last]), (0, net.v_lon[first])]);
    net.pair_geom.edit()[0] = (0, 2);
    assert_eq!(seconds(&net, &end, true), 111);
    net.geom.edit()[1] = (0, net.v_lon[last]);
    assert_eq!(seconds(&net, &end, true), 112);
}
#[test]
fn forward_and_reverse_car_checks_share_only_immutable_turn_rules() {
    use super::{St, NONE};
    use crate::street::{flags::RESTRICTION_START, TurnRestriction};
    let rule = TurnRestriction {
        relation: 1,
        only: false,
        from_edge: 0,
        via_edges: vec![2, 4, 6],
        to_edge: 8,
    };
    let mut net = StreetNetwork::default();
    net.edge_flags.push(RESTRICTION_START);
    net.restrictions.push(rule.clone());
    net.reverse_restrictions.push(rule.clone());
    net.restriction_starts.push((0, 0));
    let check = |reverse: bool| {
        let edges = if reverse {
            [8, 6, 4, 2, 0]
        } else {
            [0, 2, 4, 6, 8]
        };
        let mut router = Router::new(&net, Mode::Car, Req::new(3.6, 12., 2), reverse);
        router.via_choices = Some(Vec::new());
        let mut state = St {
            credit: 0,
            vertex: 0,
            back_edge: edges[0] as i32,
            dur: 0,
            dist: 0,
            mode: Mode::Car,
            back: NONE,
            tr: NONE,
        };
        router.start_turn_restriction(Mode::Car, &mut state);
        for &edge in &edges[1..4] {
            let away = router.can_turn_from(&state, 10).unwrap().unwrap();
            assert!(away.is_empty());
            let next = router.can_turn_from(&state, edge).unwrap().unwrap();
            assert_eq!(next.len(), 1);
            state.tr = router.maps.len() as u32;
            router.maps.push(next);
        }
        assert!(router.can_turn_from(&state, edges[4]).is_none());
        assert!(router.can_turn_from(&state, 10).is_some());
        state.mode = Mode::Bicycle;
        assert!(router.can_turn_from(&state, edges[4]).is_some());
    };
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let check = &check;
            scope.spawn(move || {
                for round in 0..32 {
                    check((round + worker) % 2 == 0);
                }
            });
        }
    });
    assert_eq!(net.restrictions.as_slice(), std::slice::from_ref(&rule));
    assert_eq!(net.reverse_restrictions, [rule]);
}
