use super::*;
use crate::street::link::find_split;
use crate::street::router::{access_search_from, Mode, ModeGraph, Search};
use crate::street::{
    flags::{ALLOWS_PEDESTRIAN, LINK},
    link::Split,
    StreetNetwork,
};

fn limits(speed_mps: f32, seconds: i32) -> AccessLimits {
    AccessLimits {
        speed_mps,
        seconds,
        cancel: crate::CancelToken::new(),
    }
}

fn grid() -> (crate::Network, Split) {
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let split = find_split(graph.street(), 38.9, -77.05, Mode::Walk, &mut Vec::new()).unwrap();
    (graph, split)
}

// Only the connector contributes to a landing. At one metre per second
// the offset in metres equals the access cost in seconds.
fn landing(split: Split, metres: i32) -> Split {
    Split {
        vertex1: split.vertex0,
        distance0_mm: 0,
        distance1_mm: 0,
        distance_to_edge_mm: metres * 1000,
        ..split
    }
}

#[test]
fn short_and_wide_walks_preserve_the_origin_beyond_the_horizon() {
    let (graph, split) = grid();
    let street = graph.street();
    let dest = find_split(street, 38.905, -77.04, Mode::Walk, &mut Vec::new());
    assert!(dest.is_some());
    let points = [Some(split), None, dest];
    let mode = ModeGraph::with_speeds(street, Mode::Walk, 3.6, 12., 2);
    let mut reference = Search::new(street);
    let (mut expected, mut actual) = (Vec::new(), Vec::new());
    let marker = i32::from(u16::MAX);
    for (off, horizon) in [
        (marker - 1, 60),
        (marker, 60),
        (marker + 1, 60),
        (0, marker - 1),
        (0, marker),
        (0, marker + 1),
        (0, i32::MAX),
    ] {
        let origin = landing(split, off);
        let mut walk = PointAccess::default();
        assert_eq!(walk.distance(origin.vertex0), i32::MAX);
        for (source, limit) in [(&origin, horizon), (&split, 1), (&origin, horizon)] {
            access_search_from(
                street,
                &mode,
                None,
                source,
                &points,
                limit,
                &mut reference,
                &mut expected,
            );
            walk.access(street, source, &points, &limits(1., limit), &mut actual)
                .unwrap();
            // After widening, a later short origin reuses the full buffer.
            assert_eq!(walk.compact(), off < marker && horizon <= marker);
            assert_eq!(actual, expected);
            for (v, &t) in reference.vertex_time().iter().enumerate() {
                assert_eq!(
                    walk.distance(v as u32),
                    t,
                    "vertex {v}, origin {off}, limit {limit}"
                );
            }
        }
        if off >= horizon {
            assert_eq!(walk.distance(origin.vertex0), off);
        }
    }
}

#[test]
fn either_endpoint_can_widen_reused_labels() {
    let (graph, split) = grid();
    let street = graph.street();
    let marker = i32::from(u16::MAX);
    for (first, last) in [(0, marker), (marker, 0)] {
        let distant = Split {
            distance0_mm: first * 1000,
            distance1_mm: last * 1000,
            distance_to_edge_mm: 0,
            ..split
        };
        let mut walk = PointAccess::default();
        let mut direct = Vec::new();
        walk.access(street, &split, &[], &limits(1., 1200), &mut direct)
            .unwrap();
        assert!(walk.compact());
        // The exclusive one-second limit cannot add an arrival from
        // another edge. Both endpoints still carry their input costs.
        walk.access(street, &distant, &[], &limits(1., 1), &mut direct)
            .unwrap();
        assert!(!walk.compact());
        assert_eq!(walk.distance(distant.vertex0), first);
        assert_eq!(walk.distance(distant.vertex1), last);
        walk.access(street, &landing(split, 0), &[], &limits(1., 1), &mut direct)
            .unwrap();
        assert_eq!(walk.distance(split.vertex0), 0);
        assert_eq!(walk.distance(split.vertex1), i32::MAX);
    }
}

#[test]
fn the_last_reachable_second_is_distinct_from_an_empty_label() {
    let (graph, split) = grid();
    let mut street = graph.street().clone();
    let edge = split.edge as usize;
    assert_ne!(split.vertex0, split.vertex1);
    // From a landing, allow exactly one edge with the given whole-second cost.
    let origin = landing(split, 0);
    street.edge_flags.fill(0);
    street.edge_flags[edge] = ALLOWS_PEDESTRIAN;
    let marker = i32::from(u16::MAX);
    for duration in [marker - 1, marker, marker + 1] {
        street.pair_length_mm[edge / 2] = duration * 1000;
        let mut walk = PointAccess::default();
        for limit in [duration - 1, duration, duration + 1, duration] {
            walk.access(&street, &origin, &[], &limits(1., limit), &mut Vec::new())
                .unwrap();
            assert_eq!(
                walk.distance(split.vertex1),
                if limit > duration { duration } else { i32::MAX },
                "duration {duration}, limit {limit}"
            );
        }
    }
}

#[test]
fn walking_seconds_match_edge_state_search_including_slopes_and_links() {
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "city.zip",
            include_bytes!("../../../../../tests/fixtures/fixture.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let mut street = graph.street().clone();
    for changed in [false, true] {
        if changed {
            street.edge_slope = (0..street.n_edges())
                .map(|e| match e % 3 {
                    0 => -0.65,
                    1 => 0.3,
                    _ => 1.15,
                })
                .collect();
            for (e, f) in street.edge_flags.iter_mut().enumerate() {
                if e % 5 == 1 {
                    *f |= LINK;
                }
                if e % 13 == 2 {
                    *f &= !ALLOWS_PEDESTRIAN;
                }
            }
            for v in street.pair_length_mm.iter_mut().step_by(13) {
                *v = 0;
            }
        }
        let mut candidates = Vec::new();
        let mut points: Vec<_> = (0..13)
            .map(|i| {
                find_split(
                    &street,
                    38.9 + 0.001 * (i % 11) as f64,
                    -77.05 + 0.0017 * i as f64,
                    Mode::Walk,
                    &mut candidates,
                )
            })
            .collect();
        points.push(None);
        let mut compact = PointAccess::default();
        let mut reference = Search::new(&street);
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        for speed in [1.01, 3.6, 4.7, 9.0, 12.0] {
            let mode = ModeGraph::with_speeds(&street, Mode::Walk, speed, 12., 2);
            for limit in [1, 59, 60, 61, 301, 1200, 7200, 1] {
                for start in points.iter().flatten() {
                    access_search_from(
                        &street,
                        &mode,
                        None,
                        start,
                        &points,
                        limit,
                        &mut reference,
                        &mut expected,
                    );
                    compact
                        .access(
                            &street,
                            start,
                            &points,
                            &limits((speed * 5. / 18.) as f32, limit),
                            &mut actual,
                        )
                        .unwrap();
                    for (v, &t) in reference.vertex_time().iter().enumerate() {
                        assert_eq!(
                            compact.distance(v as u32),
                            t,
                            "vertex {v}, speed {speed}, limit {limit}, changed {changed}"
                        );
                    }
                    assert_eq!(actual, expected);
                }
            }
        }
    }
}

#[test]
fn cancel_during_edge_expansion_and_reuse_the_queue() {
    fn check<D: Labels, Q: pending::Pending>(
        frontier: &mut Frontier<D, Q>,
        street: &StreetNetwork,
        v: usize,
    ) {
        let cancel = crate::CancelToken::new();
        let mut priced = 0;
        let mut checks = 0;
        // Repeat the same root so the test always reaches a checkpoint
        // before any edge is popped. Cancelling leaves pending entries.
        frontier.relax::<false>(
            street,
            std::iter::repeat_n((v, 0, false), 2 * CHECK_INTERVAL),
            600,
            |_| {
                priced += 1;
                cancel.cancel();
                1
            },
            |_| {},
            || {
                checks += 1;
                cancel.is_cancelled()
            },
        );
        assert_eq!(checks, 1);
        assert!((1..CHECK_INTERVAL).contains(&priced));

        // Reuse a shorter horizon than any pending item. A stale
        // chain would refer to a bucket outside that horizon.
        frontier.best.reset(&[]);
        frontier.relax::<false>(
            street,
            std::iter::once((v, 0, false)),
            0,
            |_| 1,
            |_| panic!("unexpected visit"),
            || false,
        );
        for u in 0..street.n_vertices() {
            assert_eq!(frontier.distance(u as u32), i32::MAX);
        }
    }

    let (graph, split) = grid();
    let street = graph.street();
    let v = split.vertex0 as usize;
    check(
        &mut Frontier::<Pages<u16>, pending::Seconds>::new(street),
        street,
        v,
    );
    check(&mut Frontier::<Pages>::new(street), street, v);
}
