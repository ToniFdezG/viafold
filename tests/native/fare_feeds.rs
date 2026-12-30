use super::*;

fn paired() -> Network {
    let feed = include_bytes!("../fixtures/fixture.zip").as_slice();
    k::build_from_bytes(
        include_bytes!("../fixtures/grid.osm.pbf"),
        &[("west.zip", feed), ("east.zip", feed)],
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn generated_prices_cover_repeated_local_route_ids() {
    let net = paired();
    for by in ["MODE", "AGENCY_ID", "AGENCY_NAME", "GENERIC"] {
        let fare = k::setup_fare_structure(&net, 2.50, by).unwrap();
        fare.validate_for(&net).unwrap();
        let mut p = query();
        p.fare_structure = Some(Arc::new(fare));
        p.max_fare = 2.50;
        assert_eq!(travel(&net, &p), [Some(14), Some(34)]);
    }
}

fn priced(net: &Network, west: f64, east: f64) -> k::FareStructure {
    let mut fares = k::setup_fare_structure(net, 2.50, "GENERIC").unwrap();
    fares.fares_per_type[0].use_route_fare = true;
    fares.max_discounted_transfers = 0.;
    assert_eq!(fares.fares_per_route.len(), 4);
    for row in &mut fares.fares_per_route {
        row.route_fare = match row.feed_id.as_deref() {
            Some("west") => west,
            Some("east") => east,
            _ => panic!("missing feed for a repeated local ID"),
        };
    }
    fares.fares_per_route.reverse();
    fares.validate_for(net).unwrap();
    fares
}

fn params(net: &Network, fares: &Arc<k::FareStructure>, feed: &str) -> TransitParams {
    let mut p = query();
    p.fare_structure = Some(Arc::clone(fares));
    p.routes = Some(
        net.transit()
            .unwrap()
            .include_routes(&[(feed, "R1"), (feed, "R2")])
            .unwrap(),
    );
    p
}

fn check_limits(net: &Network, p: &mut TransitParams, cost: f64) {
    for (cap, expected) in [
        (cost - 0.01, [None, None]),
        (cost, [Some(14), None]),
        (cost * 2. - 0.01, [Some(14), None]),
        (cost * 2., [Some(14), Some(34)]),
    ] {
        p.max_fare = cap;
        assert_eq!(travel(net, p), expected);
    }
}

#[test]
fn scoped_prices_follow_the_feed_after_reordering_rows_and_reloading() {
    let net = paired();
    let policy = priced(&net, 2.50, 4.);
    let bytes = k::write_fare_structure(&policy).unwrap();
    let restored = k::read_fare_structure(&bytes, "UTF-8").unwrap();
    assert_eq!(policy, restored);
    let fares = Arc::new(restored);
    for source in [&net, &Network::from_bytes(&net.to_bytes()).unwrap()] {
        for (feed, price) in [("west", 2.50), ("east", 4.)] {
            let mut p = params(source, &fares, feed);
            check_limits(source, &mut p, price);
            let mut journey = k::TripOptionsParams::default();
            journey.date = DAY;
            journey.departure_time = 28_500;
            journey.transit_modes = k::TransitMode::ALL.to_vec();
            journey.routes = p.routes;
            journey.time_window = 1;
            journey.max_walk_time = 5;
            journey.max_trip_duration = 60;
            journey.max_rides = 2;
            journey.max_options = 1;
            journey.criteria = vec![k::Criterion::Time];
            journey.fare_structure = Some(Arc::clone(&fares));
            journey.max_fare = price * 2. - 0.01;
            assert!(k::trip_options(source, &[A], &[B], &journey).unwrap()[0].is_empty());
            journey.max_fare = price * 2.;
            let rows = k::trip_options(source, &[A], &[B], &journey).unwrap();
            let it = rows[0][0].itinerary.as_ref().unwrap();
            assert_eq!(it.total_fare, Some(2. * price));
            let charges: Vec<_> = it
                .legs
                .iter()
                .filter(|l| l.pattern.is_some())
                .map(|leg| {
                    assert_eq!(leg.board_stop_id.split_once(':').unwrap().0, feed);
                    leg.cumulative_fare
                })
                .collect();
            assert_eq!(charges, [Some(price), Some(2. * price)]);
        }
    }
}

#[test]
fn across_feeds_the_second_line_keeps_its_own_price() {
    let net = paired();
    let mut p = query();
    p.fare_structure = Some(Arc::new(priced(&net, 2.50, 4.)));
    for (first, second) in [("west", "east"), ("east", "west")] {
        p.routes = Some(
            net.transit()
                .unwrap()
                .include_routes(&[(first, "R1"), (second, "R2")])
                .unwrap(),
        );
        for (limit, expected) in [(6.49, None), (6.50, Some(34)), (6.51, Some(34))] {
            p.max_fare = limit;
            assert_eq!(travel(&net, &p)[1], expected);
        }
        let frontier = k::pareto_frontier(&net, &[A], &[B], &p, &[6.49, 6.50, 6.51]).unwrap();
        assert_eq!(frontier.rows.len(), 1);
        assert_eq!(frontier.rows[0].monetary_cost, 6.50);
        assert_eq!(frontier.rows[0].travel_time, 34);
    }
}

#[test]
fn one_shared_row_and_separate_rows_can_cover_different_routes() {
    let net = paired();
    let mut fares = priced(&net, 2.50, 4.);
    fares
        .fares_per_route
        .retain(|r| r.route_id.as_deref() != Some("R2") || r.feed_id.as_deref() == Some("west"));
    for row in &mut fares.fares_per_route {
        if row.route_id.as_deref() == Some("R2") {
            row.feed_id = None;
        }
    }
    let bytes = k::write_fare_structure(&fares).unwrap();
    assert_eq!(k::read_fare_structure(&bytes, "UTF-8").unwrap(), fares);
    let fares = Arc::new(fares);
    for (feed, total) in [("west", 5.), ("east", 6.50)] {
        let mut p = params(&net, &fares, feed);
        p.max_fare = total - 0.01;
        assert_eq!(travel(&net, &p)[1], None);
        p.max_fare = total;
        assert_eq!(travel(&net, &p)[1], Some(34));
    }
    // A legacy policy has one row per agency and local route ID.
    let mut old = k::setup_fare_structure(&base(), 3., "GENERIC").unwrap();
    assert!(old.fares_per_route.iter().all(|r| r.feed_id.is_none()));
    old.max_discounted_transfers = 0.;
    old.validate_for(&net).unwrap();
    let old = Arc::new(old);
    for feed in ["west", "east"] {
        check_limits(&net, &mut params(&net, &old, feed), 3.);
    }
}

#[test]
fn ambiguous_unknown_and_partial_prices_are_refused() {
    let net = paired();
    let original = priced(&net, 2.50, 4.);
    let invalid = |feed: Option<&str>| {
        let mut policy = original.clone();
        let mut extra = policy.fares_per_route[0].clone();
        extra.feed_id = feed.map(str::to_owned);
        policy.fares_per_route.push(extra);
        policy
    };
    for feed in [
        None,
        Some("west"),
        Some("east"),
        Some(""),
        Some("  "),
        Some("a:b"),
    ] {
        assert!(invalid(feed).validate().is_err());
    }
    let unknown = invalid(Some("typo"));
    unknown.validate().unwrap();
    assert!(unknown.validate_for(&net).is_err());
    let mut partial = original;
    partial.fares_per_route.pop();
    partial.validate().unwrap();
    assert!(partial.validate_for(&net).is_err());
    let mut p = query();
    p.fare_structure = Some(Arc::new(partial));
    assert!(matches!(
        k::transit_travel_time_matrix(&net, &[A], &[X], &p),
        Err(k::RouteError::Invalid(_))
    ));
}

#[test]
fn independent_readers_can_reverse_prices_and_interrupt_one_query() {
    let net = &paired();
    let policies = [
        Arc::new(priced(net, 2.50, 4.)),
        Arc::new(priced(net, 4., 2.50)),
    ];
    let ready = &std::sync::Barrier::new(8);
    std::thread::scope(|s| {
        for i in 0..8 {
            let feed = ["west", "east"][i % 2];
            let fares = &policies[(i / 2) % 2];
            let cost = [2.50, 4., 4., 2.50][i % 4];
            s.spawn(move || {
                let mut p = params(net, fares, feed);
                ready.wait();
                if i == 0 {
                    p.cancel.cancel();
                    assert!(matches!(
                        k::transit_travel_time_matrix(net, &[A], &[X], &p),
                        Err(k::RouteError::Cancelled)
                    ));
                    p.cancel = k::CancelToken::new();
                }
                check_limits(net, &mut p, cost);
            });
        }
    });
}

#[test]
fn feed_labels_keep_literal_missing_markers_and_punctuation() {
    let feed = include_bytes!("../fixtures/pass_through.zip").as_slice();
    let graph = |a, b| {
        k::build_from_bytes(
            include_bytes!("../fixtures/grid.osm.pbf"),
            &[(a, feed), (b, feed)],
            &Default::default(),
        )
        .unwrap()
    };
    let net = graph("NA.zip", "a, \"b\".zip");
    let policy = k::setup_fare_structure(&net, 2.50, "GENERIC").unwrap();
    let bytes = k::write_fare_structure(&policy).unwrap();
    let restored = k::read_fare_structure(&bytes, "UTF-8").unwrap();
    assert_eq!(policy, restored);
    restored.validate_for(&net).unwrap();
    for feed in ["NA", "a, \"b\""] {
        assert!(restored.fares_per_route.iter().any(|r| r.feed_id.as_deref() == Some(feed) && r.route_id.as_deref() == Some("L:1")));
    }
    for (a, b) in [("a.zip", "a.zip"), ("a:b.zip", "a.zip")] {
        let ambiguous = graph(a, b);
        assert!(k::setup_fare_structure(&ambiguous, 2.50, "GENERIC").is_err());
    }
}

#[test]
fn add_only_the_transfer_prices_needed_by_a_network() {
    let net = paired();
    let mut fares =
        k::setup_fare_structure_with_transfers(&net, 2.50, "GENERIC", k::InitialTransfers::None)
            .unwrap();
    assert!(fares.fares_per_transfer.is_empty());
    let mut p = query();
    p.max_fare = 3.25;
    p.fare_structure = Some(Arc::new(fares.clone()));
    assert_eq!(travel(&net, &p), [Some(14), None]);

    let mut rule = k::FarePerTransfer::default();
    rule.first_leg = Some("GENERIC".into());
    rule.second_leg = Some("GENERIC".into());
    rule.fare = 3.25;
    fares.fares_per_transfer.push(rule);
    fares.validate_for(&net).unwrap();
    let bytes = k::write_fare_structure(&fares).unwrap();
    let policy = k::read_fare_structure(&bytes, "UTF-8").unwrap();
    p.fare_structure = Some(Arc::new(policy));
    assert_eq!(travel(&net, &p), [Some(14), Some(34)]);
    p.max_fare = 3.24;
    assert_eq!(travel(&net, &p), [Some(14), None]);

    let full = k::setup_fare_structure_with_transfers(
        &net,
        2.50,
        "GENERIC",
        k::InitialTransfers::AllPairs { max_bytes: 4096 },
    )
    .unwrap();
    assert_eq!(
        full,
        k::setup_fare_structure(&net, 2.50, "GENERIC").unwrap()
    );
}
