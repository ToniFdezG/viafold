//! Index reuse should preserve the whole search, including the last
//! departure and each time, ride and walking bound at every stop.
use super::{Cache, Config, Network, StopLeg};
use crate::options::{bounds::Bounds, Criteria};
use crate::{build_from_bytes, CancelToken, PathwayTiming};
use std::sync::Arc;

pub(super) fn config() -> Config {
    Config {
        timing: Default::default(),
        max_rides: 3,
        max_t: 5400,
        walk_mms: 1000,
        max_transfer_mm: 900_000,
        criteria: Criteria {
            time: true,
            walk: true,
            transfers: true,
            fare: false,
        },
        max_fare: i32::MAX,
    }
}

#[test]
fn keep_vehicles_but_reprice_walks_and_destination_bounds() {
    let mut distinct = false;
    let mut verified = 0;
    for feed in [
        include_bytes!("../../../../../tests/fixtures/station_change.zip").as_slice(),
        include_bytes!("../../../../../tests/fixtures/headways.zip"),
        include_bytes!("../../../../../tests/fixtures/through.zip"),
    ] {
        let g = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[("service", feed)],
            &Default::default(),
        )
        .unwrap();
        let cache = Cache::default();
        let cancel = CancelToken::new();
        let (layer, data) = g.transit_parts().unwrap();
        let allowed = vec![true; layer.n_patterns()];
        let active = vec![true; layer.n_services()];
        let old = Network::new(
            layer,
            &data.transfers,
            &allowed,
            &active,
            None,
            config(),
            cache.reader(&crate::CancelToken::new()),
        )
        .unwrap();
        let old_graph = old.graph.as_ref().unwrap();
        let n = layer.n_stops();
        for (rate, clock, limit) in [
            (1000, PathwayTiming::PerStep, 900_000),
            (1000, PathwayTiming::PerStep, 0),
            (1500, PathwayTiming::PerStep, 900_000),
            (1500, PathwayTiming::Otp, 900_000),
            (1250, PathwayTiming::Otp, 400_000),
            (1000, PathwayTiming::PerStep, 900_000),
        ] {
            let view = g
                .at_pathway_speed(f64::from(rate) * 0.0036, clock, &cancel)
                .unwrap();
            let table = &view.as_ref().unwrap_or(data).transfers;
            let make = |cache: &Cache| {
                Network::new(
                    layer,
                    table,
                    &allowed,
                    &active,
                    None,
                    Config {
                        walk_mms: rate,
                        max_transfer_mm: limit,
                        ..config()
                    },
                    cache.reader(&crate::CancelToken::new()),
                )
                .unwrap()
            };
            let hit = make(&cache);
            let fresh = make(&Cache::default());
            assert!(Arc::ptr_eq(&old.runs, &hit.runs));
            assert!(Arc::ptr_eq(&old.links, &hit.links));
            let hit_graph = hit.graph.as_ref().unwrap();
            assert!(Arc::ptr_eq(hit_graph, make(&cache).graph.as_ref().unwrap()));
            for i in 0..n {
                assert!(hit_graph.incoming_walks(i).eq(fresh
                    .graph
                    .as_ref()
                    .unwrap()
                    .incoming_walks(i)));
                distinct |= !hit_graph.incoming_walks(i).eq(old_graph.incoming_walks(i));
                let exits = [StopLeg {
                    stop: i as u32,
                    secs: 5,
                    walk: 5,
                }];
                let expected = Bounds::new(&fresh, &exits);
                for start in 0..n {
                    let access = [StopLeg {
                        stop: start as u32,
                        secs: 1,
                        walk: 1,
                    }];
                    for deadline in [30604, 30605, 30606] {
                        let query = |sn: &Network| {
                            sn.departure_hint(&access, &exits, None, 27000, deadline, &cancel)
                                .unwrap()
                        };
                        let hint = query(&fresh);
                        assert_eq!(hint, query(&hit));
                        verified += usize::from(hint.is_some());
                    }
                }
                for _ in 0..2 {
                    let actual = Bounds::for_pair(&hit, &exits, true);
                    assert_eq!(actual.on, expected.on);
                    assert_eq!(actual.off, expected.off);
                }
            }
        }
        for select in 0..3 {
            let (mut services, mut routes, mut cfg) = (active.clone(), allowed.clone(), config());
            match select {
                0 => services[0] = false,
                1 => routes[0] = false,
                _ => cfg.timing.equal_stops = !cfg.timing.equal_stops,
            }
            let base = Network::new(
                layer,
                &data.transfers,
                &allowed,
                &active,
                None,
                config(),
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap();
            let other = Network::new(
                layer,
                &data.transfers,
                &routes,
                &services,
                None,
                cfg,
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap();
            assert!(!Arc::ptr_eq(&base.runs, &other.runs));
            assert!(!Arc::ptr_eq(&base.links, &other.links));
        }
    }
    assert!(verified > 0);
    assert!(distinct, "the test must see a changed incoming transfer");
}

#[test]
fn frequency_assignment_keeps_journey_bounds_lazy_and_reusable() {
    for feed in [
        include_bytes!("../../../../../tests/fixtures/frequency_assignment.zip").as_slice(),
        include_bytes!("../../../../../tests/fixtures/through.zip"),
        include_bytes!("../../../../../tests/fixtures/station_change.zip"),
    ] {
        let graph = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[("service", feed)],
            &Default::default(),
        )
        .unwrap();
        let cache = Cache::default();
        let (layer, data) = graph.transit_parts().unwrap();
        let allowed = vec![true; layer.n_patterns()];
        let active = vec![true; layer.n_services()];
        let rates = |allowed: &[bool], cfg| {
            Network::for_rates(
                layer,
                &data.transfers,
                allowed,
                &active,
                cfg,
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap()
        };
        let journey = |cache: &Cache| {
            Network::new(
                layer,
                &data.transfers,
                &allowed,
                &active,
                None,
                config(),
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap()
        };
        let bare = rates(&allowed, config());
        assert!(bare.graph.is_none());
        let scheduled = journey(&cache);
        assert!(Arc::ptr_eq(&bare.runs, &scheduled.runs));
        assert!(Arc::ptr_eq(&bare.links, &scheduled.links));
        let present = scheduled.graph.as_ref().unwrap();
        let independent = journey(&Cache::default());
        let reference = independent.graph.as_ref().unwrap();
        for stop in 0..layer.n_stops() {
            assert!(present
                .incoming_walks(stop)
                .eq(reference.incoming_walks(stop)));
        }
        let other = rates(
            &allowed,
            Config {
                walk_mms: 1300,
                max_transfer_mm: 0,
                ..config()
            },
        );
        assert!(other.graph.is_none());
        assert!(Arc::ptr_eq(&other.runs, &scheduled.runs));
        assert!(Arc::ptr_eq(
            present,
            journey(&cache).graph.as_ref().unwrap()
        ));
        let mut fewer = allowed.clone();
        fewer[0] = false;
        let filtered = rates(&fewer, config());
        assert!(filtered.runs[0].is_none());
        assert!(!Arc::ptr_eq(&filtered.runs, &scheduled.runs));
        let restored = journey(&cache);
        assert!(restored.graph.is_some());
        assert!(!Arc::ptr_eq(&restored.runs, &filtered.runs));
        assert!(scheduled.runs[0].is_some());
    }
}

#[test]
fn simultaneous_misses_share_runs_links_and_walking_bounds() {
    use std::sync::Barrier;
    let graph = build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "service",
            include_bytes!("../../../../../tests/fixtures/through.zip"),
        )],
        &Default::default(),
    )
    .unwrap();
    let (layer, data) = graph.transit_parts().unwrap();
    let allowed = vec![true; layer.n_patterns()];
    let active = vec![true; layer.n_services()];
    let cache = Cache::default();
    let start = Barrier::new(16);

    std::thread::scope(|scope| {
        let jobs = std::array::from_fn::<_, 16, _>(|_| {
            scope.spawn(|| {
                start.wait();
                Network::new(
                    layer,
                    &data.transfers,
                    &allowed,
                    &active,
                    None,
                    config(),
                    cache.reader(&crate::CancelToken::new()),
                )
                .unwrap()
            })
        });
        let views = jobs.map(|job| job.join().unwrap());
        for v in &views {
            assert!(Arc::ptr_eq(&views[0].runs, &v.runs));
            assert!(Arc::ptr_eq(&views[0].links, &v.links));
            assert!(Arc::ptr_eq(
                views[0].graph.as_ref().unwrap(),
                v.graph.as_ref().unwrap()
            ));
        }
    })
}
