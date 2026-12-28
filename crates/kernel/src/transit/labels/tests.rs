//! Exact text, missing fields and identifier scope on both read paths.
use super::*;
use crate::{build_from_bytes, Network};

#[test]
fn empty_values_and_repeated_unicode_survive_index_clear() {
    let source: Vec<_> = (0..Index::MAX_KEYS).map(|i| format!("block:{i}")).collect();
    let mut labels = Labels::default();
    let mut writer = Index::default();
    assert!(writer.store(&mut labels, None).is_none());
    let empty = writer.store(&mut labels, Some("")).unwrap();
    let a = writer.store(&mut labels, Some("Musée → 駅")).unwrap();
    assert_eq!(writer.store(&mut labels, Some("Musée → 駅")), Some(a));
    let mut keys = Vec::new();
    for x in &source {
        keys.push(writer.store(&mut labels, Some(x)).unwrap());
        assert!(writer.known.len() <= Index::MAX_KEYS);
    }
    let b = writer.store(&mut labels, Some("Musée → 駅")).unwrap();
    assert_ne!(a, b);
    drop(writer);
    labels.finish();
    assert_eq!(labels.text(a), labels.text(b));
    assert_eq!(labels.text(a), "Musée → 駅");
    assert_eq!(labels.text(empty), "");
    for (s, key) in source.iter().zip(keys) {
        assert_eq!(labels.text(key), s);
    }
}

#[test]
fn fleet_and_destination_text_can_be_borrowed_in_distinct_feeds_after_reload() {
    let fleet = include_bytes!("../../../../../tests/fixtures/fleet.zip").as_slice();
    let through = include_bytes!("../../../../../tests/fixtures/through.zip").as_slice();
    let g = build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[
            ("red.zip", fleet),
            ("blue.zip", fleet),
            ("metro.zip", through),
        ],
        &Default::default(),
    )
    .unwrap();
    let bytes = g.to_bytes();
    let restored = Network::from_bytes(&bytes).unwrap();
    assert_eq!(restored.to_bytes(), bytes);
    for graph in [&g, &restored] {
        let layer = graph.layer();
        let mut blocks = Vec::new();
        for p in &layer.patterns {
            for t in &p.trips {
                if let Some(id) = layer.block_id(t) {
                    blocks.push((layer.route_key(p).unwrap().0, id));
                }
            }
        }
        blocks.sort_unstable();
        assert_eq!(
            blocks,
            [("blue", "run:1"); 3]
                .into_iter()
                .chain([("red", "run:1"); 3])
                .collect::<Vec<_>>()
        );
        for (feed, id, name) in [
            ("metro", "A:1", Some("駅")),
            ("metro", "B:2", Some("Musée")),
            ("blue", "T1", None),
        ] {
            let trip = layer.vehicle(feed, id, 20260715).unwrap().unwrap();
            assert_eq!(trip.headsign(), name);
        }
    }
}
