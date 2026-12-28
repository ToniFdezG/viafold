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
        for xy in [(38.900, -77.050), (38.905, -77.040), (38.910, -77.030)] {
            for reverse in [true, false] {
                visits += check(&streets, &stops, xy, 3.6, 1000, reverse);
            }
        }
    }
    assert!(visits > 0);
}
