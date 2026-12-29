use super::*;
use std::mem::size_of;

fn key(i: usize) -> Key {
    Key::new(
        Path::Endpoint {
            split: Split {
                edge: 2 * i as u32,
                vertex0: 0,
                vertex1: 1,
                distance0_mm: 100,
                distance1_mm: 200,
                distance_to_edge_mm: 0,
                seg: 0,
                fixed_lat: 0,
                fixed_lon: 0,
            },
            reverse: false,
            exclusive_limit: 601,
        },
        Req::new(3.6, 12., 2),
    )
}

fn entry(count: usize) -> Saved {
    Saved::Endpoint(Arc::new(Entry {
        trace: Arc::default(),
        legs: vec![
            StopLeg {
                stop: 0,
                secs: 1,
                walk: 1
            };
            count
        ]
        .into_boxed_slice(),
    }))
}

#[test]
fn one_off_points_do_not_keep_replacing_popular_walks() {
    let mut store = Store::default();
    assert!(store.admit(key(0)));
    for i in 0..MAX_ENTRIES {
        store.keep(key(i), entry(1));
    }
    for i in MAX_ENTRIES..2 * MAX_ENTRIES {
        assert!(!store.admit(key(i)));
    }
    assert!(store.admit(key(MAX_ENTRIES)));
    assert!(store.admit(key(MAX_ENTRIES + 1)));
    assert_eq!(store.recent.len(), MAX_ENTRIES);
    assert!(store.find(key(0)).is_some());
}

#[test]
fn bounded_fifo_keeps_live_readers_valid_across_replacement() {
    let mut store = Store::default();
    for i in 0..MAX_ENTRIES {
        store.keep(key(i), entry(1));
    }
    let Saved::Endpoint(reader) = store.find(key(0)).unwrap() else {
        unreachable!()
    };
    store.keep(key(0), entry(2));
    assert_eq!(store.bytes, MAX_ENTRIES * size_of::<StopLeg>());
    assert!(matches!(store.find(key(0)),Some(Saved::Endpoint(hit)) if Arc::ptr_eq(&reader,&hit)));
    store.keep(key(MAX_ENTRIES), entry(1));
    assert!(store.find(key(0)).is_none());
    assert_eq!(reader.legs.len(), 1);
    assert!(store.find(key(1)).is_some());
    assert_eq!(store.entries.len(), MAX_ENTRIES);
}

#[test]
fn reject_oversize_payloads_and_evict_by_bytes_independently_of_count() {
    let mut store = Store::default();
    let size = MAX_ENTRY / size_of::<StopLeg>();
    let fits = MAX_PAYLOAD / (size * size_of::<StopLeg>());
    for i in 0..fits {
        store.keep(key(i), entry(size));
    }
    store.keep(key(fits), entry(size + 1));
    assert!(store.find(key(0)).is_some());
    assert!(store.find(key(fits)).is_none());
    store.keep(key(fits), entry(size));
    assert!(store.find(key(0)).is_none());
    assert!(store.find(key(fits)).is_some());
    assert_eq!(store.entries.len(), fits);
    assert_eq!(store.bytes, fits * size * size_of::<StopLeg>());
    assert!(store.bytes <= MAX_PAYLOAD);
}

#[test]
fn one_pair_keeps_both_endpoints_and_the_verified_change() {
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "service",
            include_bytes!("../../../../../../../tests/fixtures/station_change.zip"),
        )],
        &Default::default(),
    )
    .unwrap();
    let p = crate::TripOptionsParams {
        date: 20260715,
        departure_time: 28500,
        transit_modes: crate::TransitMode::ALL.to_vec(),
        max_walk_time: 5,
        max_trip_duration: 60,
        time_window: 1,
        max_rides: 2,
        n_threads: 1,
        timing: crate::TimingPolicy {
            walk_intersections: true,
            board_slack_s: 0,
            pathway_timing: crate::PathwayTiming::Otp,
            exact_entrances: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let run = |p: &crate::TripOptionsParams| {
        crate::trip_options(&graph, &[(38.9, -77.05)], &[(38.91, -77.03)], p).unwrap()
    };
    let first = run(&p);
    assert_eq!(first[0][0].transfers, 1);
    let walks = &graph.option_cache.walks;
    assert_eq!(walks.0.lock().unwrap().entries.len(), 3);
    assert_eq!(first[0][0].arrival_s, run(&p)[0][0].arrival_s);
    let inspect = || {
        let store = walks.0.lock().unwrap();
        let (id, trace) = store
            .entries
            .iter()
            .find_map(|(id, entry)| match entry {
                Saved::Transfer(t) => Some((*id, Arc::clone(t))),
                _ => None,
            })
            .expect("retained transfer");
        assert_eq!(
            store.bytes,
            store.entries.iter().map(|(_, v)| v.bytes()).sum::<usize>()
        );
        (id, trace)
    };
    let (id, reader) = inspect();
    assert_eq!(reader.seconds, 30);
    assert!(reader.bytes() > size_of::<Verified>() + size_of::<u32>());
    let Path::Transfer(a, b) = id.path else {
        unreachable!()
    };
    let reverse = Key {
        path: Path::Transfer(b, a),
        ..id
    };
    assert!(walks.0.lock().unwrap().find(reverse).is_none());
    let reload = crate::Network::from_bytes(&graph.to_bytes()).unwrap();
    assert!(reload
        .option_cache
        .walks
        .0
        .lock()
        .unwrap()
        .entries
        .is_empty());
    let cold = |q: &crate::TripOptionsParams| {
        crate::trip_options(&reload, &[(38.9, -77.05)], &[(38.91, -77.03)], q).unwrap()
    };
    let mut scenario = p.clone();
    scenario.scenario.car_speed_scale = 0.9;
    assert_eq!(cold(&scenario), first);
    assert!(reload
        .option_cache
        .walks
        .0
        .lock()
        .unwrap()
        .entries
        .is_empty());
    let mut links = p.clone();
    links.osm_link_ids = true;
    assert_eq!(run(&links), cold(&links));
    assert!(reload
        .option_cache
        .walks
        .0
        .lock()
        .unwrap()
        .entries
        .iter()
        .all(|(_, x)| matches!(x, Saved::Endpoint(_))));
    assert_eq!(first[0][0].arrival_s, 30607);
    let mut shifted = p.clone();
    shifted.timing.transfer_slack_s = 61;
    shifted.timing.slack_after_minimum = true;
    assert_eq!(run(&shifted)[0][0].arrival_s, 31207);
    assert!(Arc::ptr_eq(&reader, &inspect().1));
    assert_eq!(walks.0.lock().unwrap().entries.len(), 3);
    {
        // Evict the transfer with endpoint payload even though the
        // entry count has plenty of room. Keep one live reader.
        let mut store = walks.0.lock().unwrap();
        let count = MAX_ENTRY / size_of::<StopLeg>();
        for i in 0..=MAX_PAYLOAD / MAX_ENTRY {
            store.keep(key(100 + i), entry(count));
        }
        assert!(store.entries.len() < MAX_ENTRIES);
        assert!(store.bytes <= MAX_PAYLOAD);
        assert!(store.find(id).is_none());
        assert!(!store.admit(reverse));
        assert!(store.admit(reverse));
    }
    assert_eq!(reader.seconds, 30);
    // Compare the first miss and the next admission after eviction.
    for _ in 0..2 {
        assert_eq!(first, run(&p));
    }
    let second = inspect().1;
    assert_eq!(reader.seconds, second.seconds);
    assert!(!Arc::ptr_eq(&reader, &second));
}

#[test]
fn transfer_key_uses_both_speed_precisions_and_the_full_street_policy() {
    let path = Path::Transfer(4, 5);
    let req = |speed| {
        let mut r = Req::new(speed, 12., 2);
        r.rate = crate::transit::station::Rate::new(speed, crate::PathwayTiming::Otp);
        r
    };
    let normal = req(3.6);
    let base = Key::new(path, normal);
    let slow = req(3.5999999999);
    assert_eq!(normal.walk, slow.walk);
    assert_eq!(normal.rate.mms, slow.rate.mms);
    for other in [
        slow,
        Req {
            stairs_time_factor: 1.02,
            ..normal
        },
        Req {
            walk_intersections: true,
            ..normal
        },
        Req::new(3.6, 12., 2),
        Req {
            walk: normal.walk.next_up(),
            ..normal
        },
    ] {
        assert!(base != Key::new(path, other));
    }
    assert!(base != Key::new(Path::Transfer(5, 4), normal));
    assert!(base != key(4));
}

#[test]
fn passenger_adapters_share_walks_without_reusing_a_fare_or_trip() {
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "service",
            include_bytes!("../../../../../../../tests/fixtures/station_minimum.zip"),
        )],
        &Default::default(),
    )
    .unwrap();
    let mut p = crate::ItineraryParams {
        date: 20260715,
        departure_time: 28_500,
        transit_modes: crate::TransitMode::ALL.to_vec(),
        max_walk_time: 5,
        max_trip_duration: 60,
        time_window: 1,
        max_rides: 2,
        n_threads: 1,
        ..Default::default()
    };
    let run = |g: &crate::Network, p: &crate::ItineraryParams| {
        crate::detailed_itineraries(g, &[(38.9, -77.05)], &[(38.91, -77.03)], p).unwrap()
    };
    let first = run(&graph, &p);
    assert_eq!(first[0][0].total_duration_s, 2701);
    let entries = || {
        let store = graph.option_cache.walks.0.lock().unwrap();
        store
            .entries
            .iter()
            .filter_map(|(_, item)| match item {
                Saved::Endpoint(e) => Some(Arc::clone(e)),
                Saved::Transfer(_) => None,
            })
            .collect::<Vec<_>>()
    };
    let pinned = entries();
    assert_eq!(pinned.len(), 2);

    let mut prices = crate::setup_fare_structure(&graph, 2.50, "GENERIC").unwrap();
    prices.max_discounted_transfers = 0.;
    p.fare_structure = Some(Arc::new(prices));
    p.max_fare = 4.99;
    assert!(run(&graph, &p)[0].is_empty());
    p.max_fare = 5.;
    p.departure_time = 28_858;
    let priced = run(&graph, &p);
    assert_eq!(priced[0][0].total_fare, Some(5.));
    assert_eq!(priced[0][0].departure_s, p.departure_time);
    assert_eq!(
        priced,
        run(&crate::Network::from_bytes(&graph.to_bytes()).unwrap(), &p)
    );
    p.departure_time += 1;
    assert!(run(&graph, &p)[0].is_empty());
    let warm = entries();
    assert_eq!(warm.len(), 2);
    assert!(pinned.iter().zip(warm).all(|(a, b)| Arc::ptr_eq(a, &b)));
}
