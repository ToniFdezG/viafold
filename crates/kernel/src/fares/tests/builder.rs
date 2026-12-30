//! Generated fares preserve the names used to price transfers.
use crate::fares::{read_fare_structure, setup_fare_structure, write_fare_structure};
use crate::transit::layer::RouteInfo;
use crate::TransitLayer;
use std::collections::BTreeSet;

fn agencies(names: &[String]) -> TransitLayer {
    let mut layer = TransitLayer::default();
    for (i, name) in names.iter().enumerate() {
        layer.routes.push(RouteInfo {
            agency_id: Some(i.to_string()),
            agency_name: Some(name.clone()),
            route_id: format!("line{i}"),
            short_name: Some(i.to_string()),
            route_type: 3,
            ..Default::default()
        });
    }
    layer
}

fn verify(names: Vec<String>) {
    let layer = agencies(&names);
    let fares = setup_fare_structure(&layer, 2.50, "AGENCY_NAME").unwrap();
    fares.validate().unwrap();
    let unique = names.iter().collect::<BTreeSet<_>>();
    let mut pairs = BTreeSet::new();
    for row in &fares.fares_per_transfer {
        let a = row.first_leg.as_ref().unwrap();
        let b = row.second_leg.as_ref().unwrap();
        assert!(unique.contains(a) && unique.contains(b));
        assert!(pairs.insert((a, b)));
    }
    assert_eq!(pairs.len(), unique.len().pow(2));
    assert_eq!(
        fares,
        setup_fare_structure(&layer, 2.50, "AGENCY_NAME").unwrap()
    );
    let archive = write_fare_structure(&fares).unwrap();
    assert_eq!(read_fare_structure(&archive, "UTF-8").unwrap(), fares);
}

#[test]
fn generated_transfers_preserve_names_with_separators() {
    verify(
        ["A&B", "A", "B&C", "C", "T & T", "A&B", "R&D&", "空港"]
            .map(String::from)
            .to_vec(),
    );
}

#[test]
fn generated_transfers_cover_large_agency_lists() {
    verify((0..96).map(|i| format!("Transit {i:03}")).collect());
}

fn expected_order(terms: &[String]) -> Vec<usize> {
    let hashes: Vec<_> = terms
        .iter()
        .map(|s| {
            let hash = s
                .encode_utf16()
                .fold(0u32, |v, c| v.wrapping_mul(31).wrapping_add(u32::from(c)));
            (hash ^ (hash >> 16)) as usize
        })
        .collect();
    let mut buckets: Vec<Vec<usize>> = vec![vec![]; 16];
    for (i, &hash) in hashes.iter().enumerate() {
        let len = buckets.len();
        let bucket = &mut buckets[hash % len];
        bucket.push(i);
        if (len < 64 && bucket.len() > 8) || i + 1 > len * 3 / 4 {
            let mut next = vec![vec![]; len * 2];
            for index in buckets.into_iter().flatten() {
                next[hashes[index] % (len * 2)].push(index);
            }
            buckets = next;
        }
    }
    buckets.into_iter().flatten().collect()
}

#[test]
fn generated_order_matches_literal_bucket_growth() {
    for n in [
        0, 1, 2, 3, 4, 5, 6, 8, 9, 12, 13, 16, 24, 25, 30, 48, 49, 96,
    ] {
        let names: Vec<_> = (0..n).map(|i| format!("Transit {i:03}")).collect();
        let policy = setup_fare_structure(&agencies(&names), 2.50, "AGENCY_NAME").unwrap();
        let types: Vec<_> = expected_order(&names)
            .iter()
            .map(|&i| names[i].as_str())
            .collect();
        assert!(policy
            .fares_per_type
            .iter()
            .map(|r| r.fare_type.as_deref().unwrap())
            .eq(types.iter().copied()));
        let mut terms = Vec::new();
        for a in &types {
            for b in &types {
                terms.push(format!("{a}&{b}"));
            }
        }
        let order = expected_order(&terms);
        assert_eq!(policy.fares_per_transfer.len(), order.len());
        for (row, index) in policy.fares_per_transfer.iter().zip(order) {
            assert_eq!(row.first_leg.as_deref(), Some(types[index / n]));
            assert_eq!(row.second_leg.as_deref(), Some(types[index % n]));
        }
    }
}

#[test]
fn generated_orders_keep_distinct_names_in_busy_buckets() {
    let names = (0..16)
        .map(|n| {
            (0..4)
                .map(|k| if n & (1 << k) == 0 { "Aa" } else { "BB" })
                .collect::<String>()
        })
        .collect();
    verify(names);
}

#[test]
fn transfer_payload_limit_counts_both_names_in_bytes_and_is_inclusive() {
    use crate::{FarePerTransfer, InitialTransfers::AllPairs};
    let names = ["R&D", "鉄道", "A", "A"].map(str::to_string);
    let layer = agencies(&names);
    let bytes = 9 * size_of::<FarePerTransfer>() + 2 * 3 * ("R&D".len() + "鉄道".len() + 1);
    let build =
        |max_bytes| crate::fares::builder::build(&layer, 3., "AGENCY_NAME", AllPairs { max_bytes });
    assert!(matches!(
        build(bytes - 1),
        Err(crate::RouteError::Invalid(_))
    ));
    assert_eq!(build(bytes).unwrap().fares_per_transfer.len(), 9);
    assert_eq!(build(bytes + 1).unwrap(), build(bytes).unwrap());
    assert!(build(0).is_err());
    let empty = TransitLayer::default();
    let policy =
        crate::fares::builder::build(&empty, 3., "MODE", AllPairs { max_bytes: 0 }).unwrap();
    assert!(policy.fares_per_transfer.is_empty());
}

#[test]
fn a_large_network_can_start_without_generating_a_square() {
    let names = (0..4096).map(|i| format!("type{i}")).collect::<Vec<_>>();
    let layer = agencies(&names);
    let err = setup_fare_structure(&layer, 2.50, "AGENCY_NAME").unwrap_err();
    assert!(err.to_string().contains("budget"));
    let policy =
        crate::fares::builder::build(&layer, 2.50, "AGENCY_NAME", crate::InitialTransfers::None)
            .unwrap();
    policy.validate().unwrap();
    assert_eq!(policy.fares_per_type.len(), names.len());
    assert_eq!(policy.fares_per_route.len(), names.len());
    assert!(policy.fares_per_transfer.is_empty());
}
