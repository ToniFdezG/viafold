mod builder;
mod replay;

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
        assert_eq!(calc.fare([(a, 300), (second, 600)]).paid, expected);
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

#[test]
fn few_discount_rules_do_not_require_a_square_of_empty_cells() {
    let net = paired();
    let layer = net.transit().unwrap();
    let mut policy = setup_fare_structure(layer, 2.50, "GENERIC").unwrap();
    let n = 256;
    for i in 1..n {
        let mut extra = policy.fares_per_type[0].clone();
        extra.fare_type = Some(format!("type{i}"));
        policy.fares_per_type.push(extra);
    }
    let calc = FareCalculator::new(&policy, layer).unwrap();
    let table_bytes = calc.transfers.bytes();
    let linear = (n + 1) * size_of::<usize>() + size_of::<(u32, i32)>();
    assert!(
        table_bytes <= linear,
        "{table_bytes} bytes for {n} types and one discount"
    );
    assert_eq!(calc.fare([(0, 100), (1, 200)]).paid, 250);
}

#[test]
fn bound_uses_final_prices_and_active_type_fares() {
    let net = paired();
    let layer = net.transit().unwrap();
    let mut fares = setup_fare_structure(layer, 2.50, "GENERIC").unwrap();
    let mut old = fares.fares_per_transfer[0].clone();
    old.fare = 30_000_000.;
    fares.fares_per_transfer.insert(0, old);
    let mut unused = fares.fares_per_type[0].clone();
    unused.fare_type = Some("other".into());
    unused.fare = 30_000_000.;
    for count in [0, 1, 2, 48] {
        for i in 0..count {
            let mut item = unused.clone();
            item.fare_type = Some(format!("other{i}"));
            fares.fares_per_type.push(item);
        }
        let calc = FareCalculator::new(&fares, layer).unwrap();
        // Full fares and the last joint price are 250 cents each.
        let limit = ((1 << 30) - 1) / 750 - 2;
        assert!(calc.exact_within(limit));
        assert!(!calc.exact_within(limit + 1));
        assert_eq!(calc.fare([(0, 123)]).value, 250);
        fares.fares_per_transfer.reverse();
        let costly = FareCalculator::new(&fares, layer).unwrap();
        assert!(!costly.exact_within(1));
        assert_eq!(costly.fare([(0, 123)]).value, 0);
        fares.fares_per_transfer.reverse();
        fares.fares_per_type.truncate(1);
    }
}

#[test]
fn an_expired_request_stops_before_preparing_prices_or_passenger_bounds() {
    use super::incremental::FareModel;
    use crate::{CancelToken, RouteError};

    let net = paired();
    let layer = net.transit().unwrap();
    let mut fares = setup_fare_structure(layer, 2.50, "GENERIC").unwrap();
    let cancel = CancelToken::with_deadline(std::time::Instant::now());
    let calc = FareCalculator::new(&fares, layer).unwrap();
    assert!(matches!(
        FareModel::new(&calc, &cancel),
        Err(RouteError::Cancelled)
    ));
    // A prior cancellation takes precedence over a later missing rule.
    fares.fares_per_transfer[0].first_leg = None;
    assert!(matches!(
        FareCalculator::prepare(&fares, layer, &cancel),
        Err(RouteError::Cancelled)
    ));
    assert!(matches!(
        fares.validate_for(&net),
        Err(RouteError::Invalid(_))
    ));
    assert!(matches!(fares.validate(), Err(RouteError::Invalid(_))));
}
