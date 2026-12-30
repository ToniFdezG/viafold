use super::{setup_fare_structure, FareCalculator, FareProgress};
use crate::{build_from_bytes, Network};

fn paired() -> Network {
    let feed = include_bytes!("../../../../tests/fixtures/fixture.zip").as_slice();
    build_from_bytes(
        include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
        &[("west.zip", feed), ("east.zip", feed)],
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn same_route_discounts_follow_the_resolved_price_row() {
    let net = paired();
    let layer = net.transit().unwrap();
    let first = |feed: &str| layer.route_keys().position(|k| k == (feed, "R1")).unwrap() as i32;
    let (a, b) = (first("west"), first("east"));
    let mut policy = setup_fare_structure(layer, 2.50, "GENERIC").unwrap();
    let check = |calc: &FareCalculator, second, expected| {
        let start = calc.ride(&FareProgress::default(), a, 300);
        let end = calc.ride(&start, second, 600);
        assert_eq!(calc.bounds(&end).paid, expected);
        assert_eq!(calc.fare(&[(a, 300), (second, 600)]).paid, expected);
    };
    let scoped = FareCalculator::new(&policy, layer).unwrap();
    check(&scoped, a, 500);
    check(&scoped, b, 250);
    policy
        .fares_per_route
        .retain(|row| row.feed_id.as_deref() == Some("west"));
    for row in &mut policy.fares_per_route {
        row.feed_id = None;
    }
    let shared = FareCalculator::new(&policy, layer).unwrap();
    check(&shared, b, 500);
    policy.fares_per_type[0].allow_same_route_transfer = true;
    check(&FareCalculator::new(&policy, layer).unwrap(), b, 250);
}

#[test]
fn only_collisions_add_a_feed_column() {
    use super::zipio::fare_csvs;
    let net = paired();
    let policy = setup_fare_structure(net.transit().unwrap(), 2.50, "GENERIC").unwrap();
    let header =
        "agency_id,agency_name,route_id,route_short_name,route_long_name,mode,route_fare,fare_type";
    let csvs = fare_csvs(&policy, "\n").unwrap();
    assert_eq!(csvs[3].lines().next().unwrap(), format!("{header},feed_id"));

    let net = build_from_bytes(
        include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
        &[
            (
                "west.zip",
                include_bytes!("../../../../tests/fixtures/fixture.zip"),
            ),
            (
                "east.zip",
                include_bytes!("../../../../tests/fixtures/pass_through.zip"),
            ),
        ],
        &Default::default(),
    )
    .unwrap();
    let policy = setup_fare_structure(net.transit().unwrap(), 2.50, "GENERIC").unwrap();
    policy.validate_for(&net).unwrap();
    assert_eq!(policy.fares_per_route.len(), 4);
    assert!(policy.fares_per_route.iter().all(|r| r.feed_id.is_none()));
    for eol in ["\n", "\r\n"] {
        let csvs = fare_csvs(&policy, eol).unwrap();
        assert_eq!(csvs[3].lines().next().unwrap(), header);
        assert!(csvs[3].contains(&format!(
            "fixture,Fixture Transit,R1,R1,First Route,BUS,2.5,GENERIC{eol}"
        )));
    }
}
