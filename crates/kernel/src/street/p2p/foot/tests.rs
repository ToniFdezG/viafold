//! Differential tests against the retained edge-state algorithm.
use super::super::{Req, Router, StopIndex};
use crate::street::{link::find_split, Mode, StreetNetwork};
use crate::{BuildOptions, CancelToken};

fn check(
    graph: &StreetNetwork,
    stops: &StopIndex,
    point: (f64, f64),
    speed: f64,
    cap: i32,
    reverse: bool,
) -> usize {
    let Some(split) = find_split(graph, point.0, point.1, Mode::Walk, &mut Vec::new()) else {
        return 0;
    };
    let setup = || {
        let mut req = Req::new(speed, 12., 2);
        req.stairs_time_factor = 2.5;
        let mut r = Router::new(graph, Mode::Walk, req, reverse);
        r.stop_search(stops);
        r.time_limit = cap + 1;
        if reverse {
            r.set_egress_origin(split);
        } else {
            r.set_origin_split(split);
        }
        r
    };
    let token = CancelToken::new();
    let mut reference = setup();
    reference.route_edges::<false>(&token);
    let mut fast = setup();
    fast.route(&token);
    assert!(fast.walk_tree.is_some());
    assert_eq!(fast.stops_order, reference.stops_order);
    assert_eq!(fast.stops, reference.stops);
    assert_eq!(fast.states, reference.states);
    for v in 0..graph.n_vertices() as u32 {
        assert_eq!(
            fast.state_at_vertex(v),
            reference.state_at_vertex(v),
            "vertex {v}"
        );
    }
    fast.states.len()
}

#[test]
fn full_walk_trees_preserve_every_state_and_tie_in_both_directions() {
    let mut visits = 0;
    for (pbf, zip) in [
        (
            &include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf")[..],
            &include_bytes!("../../../../../../tests/fixtures/fixture.zip")[..],
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/junction.osm.pbf"),
            include_bytes!("../../../../../../tests/fixtures/pathways.zip"),
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/barriers.osm.pbf"),
            include_bytes!("../../../../../../tests/fixtures/indoor.zip"),
        ),
    ] {
        let net = crate::build_from_bytes(pbf, &[("service.zip", zip)], &BuildOptions::default())
            .unwrap();
        let street = net.street();
        let every_vertex: Vec<_> = (0..street.n_vertices() as i32).collect();
        let stops = StopIndex::new(&every_vertex, |_| true);
        for i in 0..23 {
            let point = (
                38.9 + f64::from((i * 37) % 101) / 10_000.,
                -77.05 + f64::from((i * 19) % 201) / 10_000.,
            );
            for speed in [1.5, 3.6, 6.1] {
                for limit in [0, 60, 625, 3600] {
                    for reverse in [false, true] {
                        visits += check(street, &stops, point, speed, limit, reverse);
                    }
                }
            }
        }
    }
    assert!(visits > 10_000);
}

#[test]
fn directional_links_and_equal_cost_cycles_preserve_the_incoming_edge() {
    use crate::street::flags::{ALLOWS_PEDESTRIAN, LINK};
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[],
        &BuildOptions::default(),
    )
    .unwrap();
    let mut streets = graph.street().clone();
    streets.forget_kept();
    crate::street::parkride::add_link_pair(&mut streets, 2, 2, 1000, 123);
    crate::street::build::build_adjacency(&mut streets);
    let ids: Vec<_> = (0..streets.n_vertices() as i32).collect();
    let stops = StopIndex::new(&ids, |_| true);
    let mut seed = 17_u32;
    let mut visits = 0;
    for _ in 0..24 {
        for flags in &mut streets.edge_flags {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *flags |= ALLOWS_PEDESTRIAN;
            *flags &= !LINK;
            if seed >> 30 == 0 {
                *flags |= LINK;
            }
            if seed >> 28 == 3 {
                *flags &= !ALLOWS_PEDESTRIAN;
            }
        }
        // Keep short paths at identical costs to exercise the queue's tie order.
        streets.pair_length_mm.fill(1000);
        streets.edge_slope = (0..streets.n_edges())
            .map(|i| if i % 3 == 0 { -0.67 } else { 0.25 })
            .collect();
        for xy in [(38.900, -77.050), (38.905, -77.040), (38.910, -77.030)] {
            for reverse in [true, false] {
                visits += check(&streets, &stops, xy, 3.6, 1000, reverse);
                let mut req = Req::new(4.321, 12., 2);
                req.walk_intersections = true;
                let split = find_split(&streets, xy.0, xy.1, Mode::Walk, &mut Vec::new()).unwrap();
                compare_edges(&streets, &stops, split, req, reverse, 1000);
            }
        }
    }
    assert!(visits > 0);
}

#[test]
fn timed_edge_walks_match_every_predecessor_and_partial_exit() {
    let mut improved = false;
    for (pbf, zip) in [
        (
            include_bytes!("../../../../../../tests/fixtures/junction.osm.pbf").as_slice(),
            include_bytes!("../../../../../../tests/fixtures/pathways.zip").as_slice(),
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/barriers.osm.pbf"),
            include_bytes!("../../../../../../tests/fixtures/indoor.zip"),
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
            include_bytes!("../../../../../../tests/fixtures/station_change.zip"),
        ),
    ] {
        let full =
            crate::build_from_bytes(pbf, &[("service.zip", zip)], &Default::default()).unwrap();
        let reloaded = crate::Network::from_bytes(&full.to_bytes()).unwrap();
        for graph in [full.street(), reloaded.street()] {
            improved |= compare_timed_walks(graph);
        }
    }
    assert!(improved, "a live label must improve within a single second");
}

fn compare_timed_walks(graph: &StreetNetwork) -> bool {
    let mut improved = false;
    let ids: Vec<_> = (0..graph.n_vertices() as i32).collect();
    let stops = StopIndex::new(&ids, |_| true);
    for i in 0..11 {
        let point = (38.9 + f64::from(i) * 0.001, -77.05 + f64::from(i) * 0.002);
        let Some(split) = find_split(graph, point.0, point.1, Mode::Walk, &mut Vec::new()) else {
            continue;
        };
        let speed = if i % 2 == 0 { 3.6 } else { 4.321 };
        for timing in [
            crate::PathwayTiming::PerStep,
            crate::PathwayTiming::WalkSpeed,
            crate::PathwayTiming::Otp,
        ] {
            for turns in [false, true] {
                if !turns && (!graph.has_station_edges || timing == crate::PathwayTiming::PerStep) {
                    continue;
                }
                let mut req = Req::new(speed, 12., 2);
                req.stairs_time_factor = 2.5;
                req.walk_intersections = turns;
                req.rate = crate::transit::station::Rate::new(speed, timing);
                let seconds = [1, 225, 600, 601, 602, 1801][i as usize % 6];
                for reverse in [false, true] {
                    improved |= compare_edges(graph, &stops, split, req, reverse, seconds);
                }
            }
        }
    }
    improved
}

fn compare_edges(
    graph: &StreetNetwork,
    stops: &StopIndex,
    split: super::super::Split,
    req: Req,
    reverse: bool,
    seconds: i32,
) -> bool {
    let build = |meters| {
        let mut r = Router::new(graph, Mode::Walk, req, reverse);
        r.stop_search(stops);
        r.time_limit = seconds;
        r.distance_limit_m = meters;
        if reverse {
            r.set_egress_origin(split);
        } else {
            r.set_origin_split(split);
        }
        r
    };
    let token = CancelToken::new();
    let mut reference = build(0);
    reference.route_edges::<false>(&token);
    let mut fast = build(0);
    fast.route(&token);
    assert_eq!(fast.stops_order, reference.stops_order);
    assert_eq!(fast.stops, reference.stops);
    assert_eq!(fast.states, reference.states);
    for e in 0..graph.edge_flags.len() as u32 {
        assert_eq!(fast.state_at_edge(e), reference.state_at_edge(e));
    }
    if !reverse {
        let target = find_split(graph, 38.90325, -77.04211, Mode::Walk, &mut Vec::new()).unwrap();
        assert_eq!(
            fast.state_at_split(&target),
            reference.state_at_split(&target)
        );
    }
    assert!(fast.timed.is_some());
    let mut distance = build(500);
    distance.route(&token);
    let mut multiple = build(500);
    multiple.route_edges::<false>(&token);
    assert!(distance.timed.is_none());
    assert_eq!(distance.states, multiple.states);

    let mut times = std::collections::HashMap::new();
    fast.states.iter().any(|s| {
        times
            .insert(s.back_edge, s.millis())
            .is_some_and(|old| (old + 999) / 1000 == i64::from(s.dur) && old > s.millis())
    })
}
