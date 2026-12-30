//! Independent, exhaustive selection on a small street network.
use super::*;
use crate::street::Mode;

fn streets(lat: i32, lon: i32) -> StreetNetwork {
    let mut net = StreetNetwork::default();
    for i in -5_i32..=5 {
        for j in -5_i32..=5 {
            let from = net.v_lat.len() as u32;
            let (y, x) = (lat + 12_000 * i, lon + 16_000 * j);
            net.v_lat.extend([y - 6_000, y + 6_000]);
            net.v_lon.extend([x, x]);
            net.pair_from.push(from);
            net.pair_to.push(from + 1);
            net.pair_length_mm.push(1_000_000);
            let start = net.geom.len() as u32;
            if (i + j).rem_euclid(3) == 1 {
                // A repeated point and a turn on a cell boundary.
                net.geom.edit().extend([(y, x), (y, x), (y, x + 33_000)]);
            }
            net.pair_geom.edit().push((start, net.geom.len() as u32));
            let all = ALL_ALLOWS | LINKABLE;
            net.edge_flags
                .push(if i == 3 { all & !ALLOWS_BIKE } else { all });
            net.edge_flags
                .push(if j == 2 { all & !ALLOWS_CAR } else { all });
            if i.abs() == 2 {
                net.edge_flags[from as usize + usize::from(i < 0)] &= !ALLOWS_PEDESTRIAN;
            }
            if j == -4 {
                net.edge_flags[from as usize] &= !LINKABLE;
            }
        }
    }
    net.index = EdgeIndex::build(&net);
    // Duplicate the last pair on the auxiliary grid as after a split.
    let k = net.pair_from.len() - 1;
    net.index.insert_extra(k as u32, pair_bbox(&net, k));
    net
}

fn exhaustive(
    net: &StreetNetwork,
    lat: f64,
    lon: f64,
    radius_m: f64,
    mode: Mode,
) -> Option<(u32, u32, i32, i32)> {
    let x = java_int(lon * FIXED_FACTOR);
    let y = java_int(lat * FIXED_FACTOR);
    let scale = lat.to_radians().cos();
    let radius = i64::from(java_int(radius_m / METERS_PER_DEGREE_LAT * FIXED_FACTOR));
    let required = link_flag(mode) | LINKABLE;
    let mut possible = Vec::new();
    for k in 0..net.pair_from.len() {
        let flags = &net.edge_flags[2 * k..2 * k + 2];
        if flags.iter().any(|f| f & LINKABLE == 0) {
            continue;
        }
        let points: Vec<_> = net.pair_points(k).collect();
        if flags.iter().any(|f| f & required != required) {
            if mode == Mode::Walk && flags.iter().any(|f| f & ALLOWS_PEDESTRIAN != 0) {
                for i in [0, points.len() - 1] {
                    let (py, px) = points[i];
                    let dx = ((px - x) as f64 * scale) as i64;
                    let dy = i64::from(py - y);
                    let distance = dx * dx + dy * dy;
                    if distance < radius * radius {
                        possible.push((
                            distance,
                            true,
                            (2 * k) as u32,
                            i.saturating_sub(1) as u32,
                            py,
                            px,
                        ));
                    }
                }
            }
            continue;
        }
        for (i, p) in points.windows(2).enumerate() {
            let [(a, b), (c, d)] = [p[0], p[1]];
            let t = segment_fraction(b, a, d, c, x, y, scale);
            let py = java_int(a as f64 + (c - a) as f64 * t);
            let px = java_int(b as f64 + (d - b) as f64 * t);
            let dx = ((px - x) as f64 * scale) as i64;
            let dy = i64::from(py - y);
            let distance = dx * dx + dy * dy;
            if distance < radius * radius {
                possible.push((distance, false, (2 * k) as u32, i as u32, py, px));
            }
        }
    }
    possible
        .into_iter()
        .min()
        .map(|(_, _, edge, seg, y, x)| (edge, seg, y, x))
}

#[test]
fn endpoints_obey_link_flags_radius_and_two_way_ties() {
    let both = LINKABLE | ALL_ALLOWS;
    let one = both & !ALLOWS_PEDESTRIAN;
    let mut net = StreetNetwork {
        v_lat: vec![0, 0, 0],
        v_lon: vec![0, 1_000, 2_000],
        pair_from: vec![0, 1],
        pair_to: vec![1, 2],
        pair_length_mm: vec![11_111; 2],
        edge_flags: vec![one, both, both, both],
        ..Default::default()
    };
    net.geom.edit().extend([(0, 500), (0, 500)]);
    net.pair_geom.edit().extend([(0, 2), (2, 2)]);
    let project = |net: &StreetNetwork, x, r, pairs: &[u32]| {
        select_split(net, 0, x, 1., r, Mode::Walk, pairs)
    };
    for pairs in [[0, 1, 1], [1, 0, 0]] {
        assert_eq!(project(&net, 1_000, 1, &pairs).unwrap().edge, 2);
    }
    let last = project(&net, 1_000, 1, &[0]).unwrap();
    assert_eq!((last.vertex0, last.vertex1, last.seg), (1, 1, 2));
    assert_eq!(last.landing(&net), Some(1));
    assert!(project(&net, 500, 500, &[0]).is_none());
    let first = project(&net, 500, 501, &[0]).unwrap();
    assert_eq!(first.landing(&net), Some(0));
    assert_eq!((first.vertex0, first.vertex1, first.seg), (0, 0, 0));
    net.edge_flags[0] &= !LINKABLE;
    assert!(project(&net, 0, 1, &[0]).is_none());
    net.edge_flags[0] = one;
    net.edge_flags[1] = one;
    assert!(project(&net, 0, 1, &[0]).is_none());
}

#[test]
fn every_projection_matches_a_full_scan_including_ties_and_repeated_segments() {
    let mut scratch = vec![];
    for (y, x) in [
        (0, 0),
        (-410_000_000, -771_000_000),
        (845_000_000, 1_126_000_000),
    ] {
        let net = streets(y, x);
        for mode in [Mode::Walk, Mode::Bicycle, Mode::Car] {
            for radius in [1.0, 100.0, INITIAL_LINK_RADIUS_M, LINK_RADIUS_M] {
                for i in -30_i32..=30 {
                    let lat = f64::from(y + 3709 * i) / FIXED_FACTOR;
                    let lon = f64::from(x + 8000 + (i * 8239) % 121_000) / FIXED_FACTOR;
                    let actual = find_split_radius(&net, lat, lon, radius, mode, &mut scratch);
                    assert_eq!(
                        actual.map(|s| (s.edge, s.seg, s.fixed_lat, s.fixed_lon)),
                        exhaustive(&net, lat, lon, radius, mode),
                        "{mode:?} at {lat},{lon} with {radius}"
                    );
                    scratch.reverse();
                    scratch.extend_from_within(..);
                    assert_eq!(
                        select_split(
                            &net,
                            java_int(lat * FIXED_FACTOR),
                            java_int(lon * FIXED_FACTOR),
                            lat.to_radians().cos(),
                            i64::from(java_int(radius / METERS_PER_DEGREE_LAT * FIXED_FACTOR)),
                            mode,
                            &scratch
                        ),
                        actual
                    );
                }
            }
        }
    }
}

#[test]
fn retry_on_probe_boundary_and_keep_the_original_strict_radii() {
    let point = |distance: i32| {
        let mut net = StreetNetwork {
            v_lat: vec![distance, distance],
            v_lon: vec![-200, 200],
            pair_from: vec![0],
            pair_to: vec![1],
            pair_length_mm: vec![4444],
            pair_geom: super::super::columns::Spans::Plain(vec![(0, 0)]),
            edge_flags: vec![ALL_ALLOWS | LINKABLE; 2],
            ..Default::default()
        };
        net.index = EdgeIndex::build(&net);
        net
    };
    let mut scratch = vec![];
    for dy in [
        CELL as i32 / 8 - 1,
        CELL as i32 / 8,
        CELL as i32 / 8 + 1,
        26_999,
        27_000,
        27_001,
        143_999,
        144_000,
        144_001,
    ] {
        let net = point(-dy);
        let first = find_split_radius(
            &net,
            0.,
            0.,
            INITIAL_LINK_RADIUS_M,
            Mode::Walk,
            &mut scratch,
        );
        let result = find_split(&net, 0., 0., Mode::Walk, &mut scratch);
        assert_eq!(first.is_some(), dy < 27_000);
        assert_eq!(result.map(|s| s.fixed_lat), (dy < 144_000).then_some(-dy));
    }
}

#[test]
fn an_impossible_link_array_does_not_unwind() {
    let net = StreetNetwork::default();
    let result = link_points(
        &net,
        usize::MAX,
        |_| unreachable!(),
        Mode::Walk,
        4,
        &crate::CancelToken::new(),
    );
    assert!(matches!(result, Err(crate::RouteError::Invalid(_))));
}

#[test]
fn split_order_survives_partial_batches_and_cancellation() {
    let street = streets(0, 0);
    let point = |i: usize| {
        if i.is_multiple_of(29) {
            (2., 3.)
        } else {
            ((i % 13) as f64 / 1800., -((i % 37) as f64) / 4900.)
        }
    };
    for count in [0, 1, 511, 512, 513, 1539] {
        let expected = (0..count)
            .map(|i| {
                let (lat, lon) = point(i);
                find_split(&street, lat, lon, Mode::Walk, &mut Vec::new())
            })
            .collect::<Vec<_>>();
        for workers in [1, 2, 8] {
            let cancel = crate::CancelToken::new();
            let actual = link_points(&street, count, point, Mode::Walk, workers, &cancel).unwrap();
            assert_eq!(actual, expected);
            if count != 0 {
                let cancelled = link_points(
                    &street,
                    count,
                    |i| {
                        if i == count - 1 {
                            cancel.cancel();
                        }
                        point(i)
                    },
                    Mode::Walk,
                    workers,
                    &cancel,
                );
                assert_eq!(cancelled, Err(crate::RouteError::Cancelled));
            }
        }
    }
}
