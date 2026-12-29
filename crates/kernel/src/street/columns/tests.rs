use super::*;

#[test]
fn way_ids_promote_once_and_keep_station_keys() {
    let mut ids = WayIds::default();
    let mut reference = Vec::new();
    for x in [0, -1, i32::MIN, i32::MAX] {
        ids.push(i64::from(x));
        reference.push(i64::from(x));
        assert!(matches!(ids, WayIds::Small(_)));
    }
    let before = ids.clone();
    for x in [i64::MAX, 1, i64::MIN, -9] {
        ids.push(x);
        reference.push(x);
        assert!(matches!(ids, WayIds::Wide(_)));
        assert!(ids.iter().eq(reference.iter().copied()));
        let read = WayIds::from(reference.clone());
        assert!(read.iter().eq(ids.iter()));
    }
    assert!(matches!(before, WayIds::Small(_)));
    assert!(before.iter().eq([0, -1, i32::MIN.into(), i32::MAX.into()]));
}

#[test]
fn geometry_lengths_cross_the_escape_bit_without_losing_points() {
    for bits in 0..31 {
        let start = (1 << bits) - 1;
        let limit = EXCEPTION >> bits;
        let source = vec![
            (start, start),
            (0, 0),
            (0, limit - 1),
            (start, start + limit),
            (0, u32::MAX),
        ];
        let mut spans = Spans::Plain(source.clone());
        spans.compact();
        assert!(matches!(spans, Spans::Packed { .. }));
        spans.compact();
        assert!(spans.iter().eq(source.iter().copied()));
        let mut changed = spans.clone();
        changed.edit()[1] = (1, 2);
        changed.edit().push((0, 0));
        changed.compact();
        assert_eq!(spans.get(1), (0, 0));
        assert_eq!(changed.get(1), (1, 2));
        assert_eq!(changed.get(5), (0, 0));
    }
    for source in [
        vec![],
        vec![(u32::MAX, u32::MAX)],
        vec![(0, u32::MAX), (0, 0)],
    ] {
        let mut spans = Spans::Plain(source.clone());
        spans.compact();
        assert!(matches!(spans, Spans::Plain(_)));
        assert!(spans.iter().eq(source));
    }
}

#[test]
fn any_slice_decodes_across_prefix_changes_and_signed_extremes() {
    let edge = [i32::MIN, -65537, -65536, -1, 0, 65535, 65536, i32::MAX];
    let mut source = vec![];
    for (i, &v) in edge.iter().enumerate() {
        for j in 0..32 {
            let at = if j == 31 {
                edge[(i + 1) % edge.len()]
            } else {
                v
            };
            source.push((at, v ^ j));
        }
    }
    source.extend([(0, 0), (i32::MAX, i32::MIN), (0, -1), (-1, 0)]);
    let mut compressed = Points::Plain(source.clone());
    compressed.compact();
    compressed.compact();
    assert!(matches!(compressed, Points::Packed { .. }));
    assert_eq!(compressed.len(), source.len());
    for end in 0..=source.len() {
        for start in 0..=end {
            assert!(compressed
                .range(start, end)
                .eq(source[start..end].iter().copied()));
        }
    }
    let mut derived = compressed.clone();
    derived.edit()[0] = (1, 2);
    derived.edit().push((0, 0));
    derived.compact();
    assert_eq!(derived.iter().next(), Some((1, 2)));
    assert_eq!(derived.iter().last(), Some((0, 0)));
    assert!(compressed.iter().eq(source));
}

#[test]
fn avoid_prefix_tables_without_a_memory_saving() {
    for n in [0, 1, 2, 3, 31, 32, 33, 64, 99] {
        let distinct = (0..n).map(|k| (k << 16, -k)).collect::<Vec<_>>();
        let mut points = Points::Plain(distinct.clone());
        points.compact();
        assert!(matches!(points, Points::Plain(_)));
        assert!(points.iter().eq(distinct));
    }
}

fn raw_points(ys: &[i32], xs: &[i32], vertices: &[i32]) -> Result<Points, String> {
    use crate::saved::{columns::Columns, io::Sink};
    let mut bytes = vec![];
    let mut append = |chunk: &[u8]| {
        bytes.extend_from_slice(chunk);
        Ok(())
    };
    let mut out = Sink::to(&mut append);
    out.vec(ys);
    out.vec(xs);
    out.finish().unwrap();
    Columns::decode(&mut bytes.as_slice(), bytes.len() as u64, true, |from| {
        Points::read(from, vertices, vertices)
    })
    .unwrap()
}

#[test]
fn validate_coordinates_while_reusing_the_first_column() {
    let n = 2 * 65536 + 3;
    let ys: Vec<_> = (0..n).map(|i| (i - 65536) * 29).collect();
    let xs: Vec<_> = (0..n).map(|i| (i - 3) * -19).collect();
    for size in [0, 1, 31, 32, 33, 65535, 65536, 65537, n as usize] {
        let coords = raw_points(&ys[..size], &xs[..size], &[0]).unwrap();
        assert!(coords
            .iter()
            .eq(ys.iter().copied().zip(xs.iter().copied()).take(size)));
    }
    assert!(raw_points(&ys, &xs[1..], &[]).is_err());
    // Either axis can exceed the allowed span, even when the offending
    // pair is the last unreferenced point in the final partial block.
    for flip in [false, true] {
        let mut a = vec![0; n as usize];
        let b = a.clone();
        let check = |a: &[i32], v| {
            if flip {
                raw_points(&b, a, &[v])
            } else {
                raw_points(a, &b, &[v])
            }
        };
        *a.last_mut().unwrap() = i32::MAX;
        assert!(check(&a, 0).is_ok());
        assert!(check(&a, -1).is_err());
        a[0] = -1;
        assert!(check(&a, 0).is_err());
    }
}

#[test]
fn check_range_endpoints_before_any_geometry_lookup() {
    use crate::saved::{columns::Columns, io::Sink};
    use crate::street::{
        parkride::{add_link_pair, add_vertex_fixed},
        saved::{load_arrays, save_arrays},
    };
    let mut street = crate::StreetNetwork::default();
    add_vertex_fixed(&mut street, 0, 0);
    add_vertex_fixed(&mut street, 0, 62000);
    for way in 1..=4 {
        add_link_pair(&mut street, 0, 1, 1, way);
    }
    street.geom.edit().extend([(10, 11); 33]);
    for (span, expected) in [
        ((32, 33), None),
        ((33, 33), None),
        ((3, 2), Some("ends before")),
        ((34, 34), Some("index 34")),
        ((1, u32::MAX), Some("index 4294967295")),
        ((u32::MAX, u32::MAX), Some("index 4294967295")),
    ] {
        street.pair_geom.edit()[3] = span;
        let mut bytes = vec![];
        let mut append = |chunk: &[u8]| {
            bytes.extend_from_slice(chunk);
            Ok(())
        };
        let mut out = Sink::to(&mut append);
        save_arrays(&street, &mut out);
        out.finish().unwrap();
        for known in [false, true] {
            let result = Columns::decode(
                &mut bytes.as_slice(),
                bytes.len() as u64,
                known,
                load_arrays,
            )
            .unwrap();
            match expected {
                Some(why) => assert!(result.err().is_some_and(|message| message.contains(why))),
                None => assert!(result.is_ok()),
            }
        }
    }
}

#[test]
fn keep_the_build_buffer_when_prefixes_would_cost_more() {
    // Each point here starts its own run, so there is no saving.
    for n in [1, 2, 31, 32, 33, 63, 64, 65, 8159] {
        let v: Vec<_> = (0..n).map(|i| (i << 16, -i)).collect();
        let pointer = v.as_ptr();
        let mut points = Points::Plain(v);
        points.compact();
        assert_eq!(points.edit().as_ptr(), pointer);
    }
}

#[test]
fn reuse_decoded_columns_even_just_below_the_packing_threshold() {
    for size in [1i32, 2, 3, 5, 31, 32, 33, 64, 65, 96, 97, 199, 65_539] {
        for skip in [0, 1, 2, 3] {
            let original: Vec<_> = (0..size)
                .map(|i: i32| {
                    let pos = i % 32;
                    let prefix = (i - pos.min(skip)) % 127 - 63;
                    let signed = (prefix << 16) | (i & 65535);
                    if skip % 2 == 0 {
                        (-1, signed)
                    } else {
                        (signed, -2)
                    }
                })
                .collect();
            let (ys, xs): (Vec<_>, Vec<_>) = original.iter().copied().unzip();
            let mut decoded = raw_points(&ys, &xs, &[]).unwrap();
            assert!(matches!(
                decoded,
                Points::Packed { .. } | Points::Flat { .. }
            ));
            assert!(decoded.iter().eq(original.iter().copied()));
            assert!(decoded
                .range(1, original.len())
                .eq(original[1..].iter().copied()));
            let shared = (size / 32) * skip + (size % 32 - 1).clamp(0, skip);
            let saves = shared > 2 * ((size + 31) / 32);
            assert_eq!(matches!(decoded, Points::Packed { .. }), saves);
            let mut built = Points::Plain(original.clone());
            built.compact();
            assert_eq!(matches!(built, Points::Packed { .. }), saves);
            assert!(built.iter().eq(original.iter().copied()));
            let copy = decoded.clone();
            decoded.edit().push((0, -1));
            decoded.compact();
            assert!(copy.iter().eq(original.iter().copied()));
            assert!(decoded.iter().eq(original.into_iter().chain([(0, -1)])));
        }
    }
}
