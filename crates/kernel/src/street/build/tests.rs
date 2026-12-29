use super::*;

fn check_rows(net: &StreetNetwork) {
    let n = net.n_vertices();
    assert_eq!(net.out_offsets.len(), n + 1);
    assert_eq!(net.out_edges.len(), net.n_edges());
    for v in 0..n {
        let expected = |reverse| {
            (0..net.n_edges())
                .filter(|&e| {
                    if reverse {
                        net.edge_to(e) == v
                    } else {
                        net.edge_from(e) == v
                    }
                })
                .map(|e| e as u32)
                .collect::<Vec<_>>()
        };
        assert_eq!(net.out_edges(v), expected(false));
        assert_eq!(net.in_edges(v).collect::<Vec<_>>(), expected(true));
        for reverse in [false, true] {
            let edges = net.edges(v, reverse);
            assert_eq!(edges.len(), expected(reverse).len());
            assert_eq!(edges.collect::<Vec<_>>(), expected(reverse));
        }
    }
}

#[test]
fn both_orders_match_independently_indexed_edges_after_rebuilds() {
    let mut net = StreetNetwork::default();
    build_adjacency(&mut net);
    check_rows(&net);
    net.v_lat.resize(23, 0);
    // Include parallel edges, asymmetric access masks, isolated
    // vertices, consecutive self-loops and repeated street splits.
    let mut seed = 103u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) % 21
    };
    for pairs in [0, 1, 7, 80, 900] {
        for i in 0..pairs {
            let v = next();
            net.pair_from.push(v);
            net.pair_to.push(if i % 7 < 2 { v } else { next() });
            net.edge_flags.extend([ALLOWS_CAR, ALLOWS_PEDESTRIAN]);
        }
        build_adjacency(&mut net);
        check_rows(&net);
    }
    let v = net.pair_from[0] as usize;
    let before = net.in_edges(v).collect::<Vec<_>>();
    net.pair_to[0] = 22;
    // The turn compiler can see an old adjacency just after a split.
    assert_eq!(net.in_edges(v).collect::<Vec<_>>(), before);
    build_adjacency(&mut net);
    check_rows(&net);
}

fn street(id: i64, nodes: &[i64]) -> Way {
    let labels = [
        ("highway", "residential"),
        ("maxspeed:forward", "36"),
        ("maxspeed:reverse", "18"),
    ];
    Way {
        id,
        data: WayData::compile(&labels, AccessProfile::Standard).unwrap(),
        nodes: nodes.to_vec(),
    }
}

fn extract(ways: Vec<Way>) -> Extract {
    Extract {
        node_ids: (1..=8).collect(),
        lat: vec![0; 8],
        lon: (1..=8).map(|id| id * 10_000).collect(),
        ways,
        ..Extract::default()
    }
}

#[test]
fn segment_reuse_preserves_geometry_speeds_and_partial_ways() {
    // A clipped first node creates the next vertex. A later missing
    // node truncates its way, including any geometry since the split.
    let mut ex = extract(vec![
        street(100, &[20, 1, 2, 3, 4, 5, 6, 40, 8]),
        street(200, &[6, 7, 8]),
    ]);
    ex.ref_counts = vec![1, 2, 1, 2, 1, 2, 2, 1];
    let net = network_from_extract(ex, AccessProfile::Standard, false);
    assert_eq!(net.pair_from, [0, 1, 2, 3]);
    assert_eq!(net.pair_to, [1, 2, 3, 4]);
    assert_eq!(
        net.pair_way.iter().collect::<Vec<_>>(),
        [100, 100, 200, 200]
    );
    assert_eq!(
        net.pair_geom.iter().collect::<Vec<_>>(),
        [(0, 1), (1, 2), (2, 2), (2, 2)]
    );
    assert_eq!(
        net.geom.iter().collect::<Vec<_>>(),
        [(0, node_fixed(30_000)), (0, node_fixed(50_000))]
    );
    assert_eq!(
        net.edge_speed_cms,
        [1000, 500, 1000, 500, 1000, 500, 1000, 500]
    );
    assert_eq!(
        net.envelope,
        Some((0, 0, node_fixed(20_000), node_fixed(80_000)))
    );
    check_rows(&net);
}

#[test]
fn via_way_restrictions_keep_member_nodes_when_other_geometry_is_released() {
    use pbf::{Member, MemberKind, Relation, Tags};
    let mut ex = extract(vec![
        street(30, &[4, 5]),
        street(50, &[6, 7, 8]),
        street(10, &[1, 2]),
        street(20, &[2, 3, 4]),
    ]);
    ex.member_ways_present = vec![10, 20, 30];
    let restriction = Relation {
        id: 401,
        tags: Tags(vec![("restriction".into(), "no_left_turn".into())]),
        members: [("from", 10), ("via", 20), ("to", 30)]
            .map(|(role, id)| Member {
                kind: MemberKind::Way,
                id,
                role: role.to_string(),
            })
            .to_vec(),
    };
    ex.relations = vec![restriction];
    let net = network_from_extract(ex, AccessProfile::Standard, false);
    assert_eq!(net.restrictions.len(), 1);
    let r = &net.restrictions[0];
    assert_eq!((r.from_edge, r.to_edge), (0, 4));
    assert_eq!(r.via_edges, [2]);
    assert_eq!(net.edge_flags[0] & RESTRICTION_START, RESTRICTION_START);
    assert_eq!(net.pair_way.iter().collect::<Vec<_>>(), [10, 20, 30, 50]);
}

#[test]
fn one_way_paths_count_towards_pedestrian_islands_in_either_direction() {
    // Two chains of 39 and 40 vertices. A non-pedestrian bridge never joins
    // them on foot. Two links in each chain can point either
    // way independently, so most pairs need not have a return path.
    let n = MIN_SUBGRAPH_SIZE;
    for signs in 0..4 {
        let mut net = StreetNetwork::default();
        net.v_lat.resize(2 * n - 1, 0);
        let mut want = Vec::new();
        for v in 0..2 * n - 2 {
            let i = v.saturating_sub(n - 1);
            let mut walk = [true, true];
            if v == n - 2 {
                walk.fill(false);
            } else if i == n / 2 {
                walk[signs & 1] = false;
            } else if i == n - 3 {
                walk[signs >> 1] = false;
            }
            net.pair_from.push(v as u32);
            net.pair_to.push(v as u32 + 1);
            for allowed in walk {
                let other = LINKABLE | ALLOWS_CAR | ALLOWS_BIKE;
                let flags = other | if allowed { ALLOWS_PEDESTRIAN } else { 0 };
                net.edge_flags.push(flags);
                want.push(if v < n - 1 { other } else { flags });
            }
        }
        build_adjacency(&mut net);
        prune_walking_islands(&mut net);
        for (i, flags) in want.iter().enumerate() {
            assert_eq!(net.edge_flags[i], *flags, "edge {i}, signs {signs}");
        }
    }
}

#[test]
fn only_disconnected_small_walks_are_removed() {
    // A small plaza is joined to a large component by a single
    // escalator. Its approach paths work in one direction or the
    // other. A closed gate leaves the whole plaza disconnected.
    let n = MIN_SUBGRAPH_SIZE as u32;
    let foot = ALLOWS_PEDESTRIAN;
    for bridge in [[foot, 0], [0, foot], [foot, foot], [0, 0]] {
        let mut net = StreetNetwork::default();
        net.v_lat.resize((n + 4) as usize, 0);
        for v in 0..n + 3 {
            net.pair_from.push(v);
            net.pair_to.push(v + 1);
            net.edge_flags
                .extend(if v == n - 1 { bridge } else { [foot; 2] });
        }
        for (a, b) in [(n, n), (n + 1, n + 2), (n, n + 3)] {
            net.pair_from.push(a);
            net.pair_to.push(b);
            net.edge_flags.extend([foot, foot]);
        }
        build_adjacency(&mut net);
        let mut expected = net.edge_flags.clone();
        if bridge == [0, 0] {
            expected[2 * n as usize..].fill(0);
        }
        prune_walking_islands(&mut net);
        assert_eq!(net.edge_flags, expected, "bridge {bridge:?}");
    }
}
