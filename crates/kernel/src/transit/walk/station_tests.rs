// An independent state per exact distance, vertex and incoming link
// status. No cost ordering or dominance assumption from the production search.
fn by_distance(
    net: &crate::StreetNetwork,
    seeds: &[(u32, i32)],
    reverse: bool,
    radius: i32,
    cap: i32,
    speed: i32,
) -> Vec<i32> {
    use crate::street::flags::{ALLOWS_PEDESTRIAN, LINK, PATHWAY};
    use std::collections::{HashMap, VecDeque};
    let mut shortest = vec![i32::MAX; net.n_vertices()];
    let mut work: VecDeque<_> = seeds
        .iter()
        .map(|&(v, t)| (v as usize, false, 0_i32, t))
        .collect();
    let mut best = HashMap::new();
    while let Some((v, link, d, t)) = work.pop_front() {
        for e in 0..net.n_edges() {
            let (mut a, mut b) = (net.edge_from(e), net.edge_to(e));
            if reverse {
                std::mem::swap(&mut a, &mut b);
            }
            let f = net.edge_flags[e];
            let next = f & LINK != 0;
            if a != v || (link && next) || f & ALLOWS_PEDESTRIAN == 0 {
                continue;
            }
            let mm = net.pair_length_mm[e / 2];
            if d + mm > radius {
                continue;
            }
            let charge = if f & PATHWAY == 0 {
                mm.max(1)
            } else if f >> 16 != 0 {
                (f >> 16) as i32 * speed
            } else {
                ((mm + speed - 1) / speed).max(1) * speed
            };
            let time = t + charge;
            let key = (b, next, d + mm);
            if time <= cap && time < *best.get(&key).unwrap_or(&i32::MAX) {
                best.insert(key, time);
                shortest[b] = shortest[b].min(time);
                work.push_back((b, next, d + mm, time));
            }
        }
    }
    shortest
}

#[test]
fn station_walks_match_exact_length_states_with_ties_and_reused_scratch() {
    use crate::street::{
        build::build_adjacency,
        flags::ALLOWS_PEDESTRIAN,
        parkride::{add_vertex_fixed, station_pair},
    };
    let mut street = crate::StreetNetwork::default();
    for x in 0..8 {
        add_vertex_fixed(&mut street, 0, x);
    }
    for (a, b, mm, sec, both, link) in [
        (0, 1, 6_000, 1, true, false),
        (0, 1, 1_000, 4, false, false),
        (0, 2, 1_000, 2, true, true),
        (2, 1, 2_000, 2, false, true),
        (1, 3, 1_000, 1, true, false),
        (3, 4, 0, 1, false, true),
        (4, 5, 0, 1, true, true),
        (4, 6, 2_000, 0, true, false),
        (6, 5, 1_000, 3, true, false),
        (2, 3, 2_000, 1, false, false),
        (5, 7, 3_000, 0, false, false),
        (0, 2, 2_000, 2, false, true),
    ] {
        let k = street.pair_from.len() as u32;
        station_pair(&mut street, a, b, mm, sec, both, (k, link));
        if (a, b) == (2, 3) || (a, b) == (5, 7) {
            street.edge_flags[2 * k as usize] = ALLOWS_PEDESTRIAN;
        }
    }
    build_adjacency(&mut street);
    let mut scratch = super::WalkScratch::new(&street);
    for reverse in [true, false] {
        for seeds in [
            vec![(0, 0)],
            vec![(7, 0)],
            vec![(1, 2457), (4, 1)],
            vec![(2, 0), (6, 0)],
            vec![],
        ] {
            for speed in [277, 1000, 1222, 3333] {
                for radius in [0, 999, 1_000, 3_000, 6_000, 10_000] {
                    for cap in [1, 999, 1_000, 7_000, 50_000] {
                        let expected = by_distance(&street, &seeds, reverse, radius, cap, speed);
                        if reverse {
                            scratch.station_costs::<true>(
                                &street,
                                &seeds,
                                radius,
                                cap,
                                crate::transit::station::Rate::per_step(speed),
                            );
                        } else {
                            scratch.station_costs::<false>(
                                &street,
                                &seeds,
                                radius,
                                cap,
                                crate::transit::station::Rate::per_step(speed),
                            );
                        }
                        let mut actual = vec![i32::MAX; street.n_vertices()];
                        for (v, c) in scratch.reached() {
                            assert_eq!(actual[v as usize], i32::MAX);
                            actual[v as usize] = c;
                        }
                        assert_eq!(actual,expected,"reverse {reverse} seeds {seeds:?} speed {speed} radius {radius} cap {cap}");
                        for (v, t) in expected.iter().enumerate() {
                            assert_eq!(scratch.distance(v as u32), *t);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn speed_specific_transfers_match_a_fresh_search_including_row_order() {
    let source = crate::build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[
            (
                "city.zip",
                include_bytes!("../../../../../tests/fixtures/pathways.zip"),
            ),
            (
                "other.zip",
                include_bytes!("../../../../../tests/fixtures/through.zip"),
            ),
        ],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let loaded = crate::Network::from_bytes(&source.to_bytes()).unwrap();
    for graph in [&source, &loaded] {
        let (layer, data) = graph.transit_pair().unwrap();
        assert!(data.timed_origins.iter().any(|&v| v));
        for speed in [277, 1000, 1222, 3333] {
            let compute = |reuse| {
                super::transfer_costs(
                    layer,
                    &layer.patterns_for_stop,
                    graph.street(),
                    speed,
                    reuse,
                    || Ok::<_, ()>(()),
                )
                .unwrap()
            };
            let fresh = compute(None);
            let updated = compute(Some((&*data.transfers.base, &data.timed_origins[..])));
            assert_eq!(updated, fresh);
            if speed == 1000 {
                assert_eq!(fresh.0, *data.transfers.base);
            }
        }
    }
}

#[test]
fn an_interrupted_recalculation_stops_between_rows_and_returns_no_table() {
    let source = crate::build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "city.zip",
            include_bytes!("../../../../../tests/fixtures/pathways.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let (layer, data) = source.transit_pair().unwrap();
    let original = source.to_bytes();
    let mut checks = 0;
    let result = super::transfer_costs(
        layer,
        &layer.patterns_for_stop,
        source.street(),
        1222,
        Some((&data.transfers.base, &data.timed_origins)),
        || {
            checks += 1;
            if checks == 3 {
                Err(crate::RouteError::Cancelled)
            } else {
                Ok(())
            }
        },
    );
    assert_eq!(checks, 3);
    assert_eq!(result, Err(crate::RouteError::Cancelled));
    assert_eq!(source.to_bytes(), original);
}
