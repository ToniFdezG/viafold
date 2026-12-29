//! A landing on a one-way footway is a vertex, never a shortcut
//! to the opposite end of the edge. Endpoint order follows the map.
use super::*;
use viafold::{Coordinate, Engine, StopAccessRequest, StopDirection, TravelMode};

const LANDINGS: [Point; 2] = [(38.911, -77.048), (38.911, -77.046)];
const GTFS: &[u8] = include_bytes!("../fixtures/landing_transfer.zip");
const MAPS: [&[u8]; 2] = [
    include_bytes!("../fixtures/station_forward.osm.pbf"),
    include_bytes!("../fixtures/station_backward.osm.pbf"),
];

fn point(i: usize) -> Coordinate {
    let (lat, lon) = LANDINGS[i];
    Coordinate::new(lon, lat)
}

#[test]
fn one_way_landings_allow_the_whole_path_in_only_one_direction() {
    for (entry, pbf) in MAPS.into_iter().enumerate() {
        let graph = k::build_from_bytes(pbf, &[], &Default::default()).unwrap();
        let saved = graph.to_bytes();
        for graph in [graph, Network::from_bytes(&saved).unwrap()] {
            for strategy in [
                StreetEngine::Search,
                StreetEngine::Hierarchy,
                StreetEngine::Auto,
            ] {
                let mut params = RouteParams::default();
                params.walk_speed = 3.6;
                params.max_trip_duration = 60;
                params.n_threads = 2;
                params.engine = strategy;
                let times = table(&graph, Mode::Walk, &LANDINGS, &params);
                assert_eq!(times.get(entry, 1 - entry), Some(2));
                assert_eq!(times.get(1 - entry, entry), Some(6));
                for idx in 0..2 {
                    assert_eq!(times.get(idx, idx), Some(0));
                }
            }
            let engine = Engine::new(graph).unwrap();
            let mut q = directions::request();
            q.mode = TravelMode::Walk;
            q.limits.walk_minutes = 10;
            q.limits.max_snap_m = Some(1.);
            for (a, b, range) in [
                (entry, 1 - entry, 172..=174),
                (1 - entry, entry, 394..=407),
                (0, 0, 0..=0),
                (1, 1, 0..=0),
            ] {
                q.origin = point(a);
                q.destination = point(b);
                for timed in [true, false] {
                    q.policy.walk_intersections = timed;
                    for reverse in [false, true] {
                        q.arrive_by = reverse;
                        let ride = engine.route(&q).unwrap().unwrap();
                        let elapsed = ride.arrival_s - ride.departure_s;
                        assert!(
                            range.contains(&elapsed),
                            "{elapsed} s {a}->{b} reverse={reverse} timed={timed}"
                        );
                        for snap in ride.snaps {
                            assert!(snap.gap_m < 0.03);
                        }
                        if a != b {
                            let viafold::Leg::Walk(walk) = &ride.journey.legs[0] else {
                                panic!("missing walk")
                            };
                            let line = &walk.geometry.as_ref().unwrap().coordinates;
                            assert_eq!(line.first(), Some(&ride.snaps[0].street));
                            assert_eq!(line.last(), Some(&ride.snaps[1].street));
                            assert_eq!(line.iter().any(|pt| pt.latitude() < 38.9101), a != entry);
                        }
                    }
                }
            }
            q.origin = Coordinate::new(-77.047, 38.911);
            q.destination = point(0);
            assert!(engine.route(&q).unwrap().is_none(), "no mid-ride entry");
        }
    }
}

#[test]
fn station_links_access_and_egress_respect_the_landing_direction() {
    let report = viafold::validate_gtfs(GTFS).unwrap();
    assert_eq!((report.high, report.medium), (0, 0));
    for (entry, pbf) in MAPS.into_iter().enumerate() {
        let graph = k::build_from_bytes(pbf, &[("walk.zip", GTFS)], &Default::default()).unwrap();
        let engine = Engine::new(Network::from_bytes(&graph.to_bytes()).unwrap()).unwrap();
        for timed in [false, true] {
            for i in [0, 1] {
                let mut walk = StopAccessRequest::new(point(i));
                walk.walk_minutes = 4;
                walk.walk_kmh = 3.6;
                walk.max_snap_m = Some(1.);
                walk.walk_intersections = timed;
                for direction in [StopDirection::ToStops, StopDirection::FromStops] {
                    walk.direction = direction;
                    let result = engine.stop_access(&walk).unwrap();
                    assert_eq!(result.stops[0].id, if i == 0 { "H:1" } else { "H:2" });
                    assert!(result.stops[0].seconds <= 1);
                    let can_cross = (direction == StopDirection::ToStops) == (i == entry);
                    assert_eq!(result.matched, if can_cross { 2 } else { 1 });
                }
            }
            let mut q = directions::request();
            q.policy.walk_intersections = timed;
            for start in [0, 1] {
                if start == entry {
                    directions::check_change(&engine, q.clone(), 172..=176);
                }
                for (reverse, at) in [(false, 28500), (true, 30605)] {
                    q.arrive_by = reverse;
                    q.at_s = at;
                    let result = engine.route(&q).unwrap();
                    assert_eq!(
                        result.is_some(),
                        start == entry,
                        "trip {start} reverse={reverse} timed={timed}"
                    );
                }
                std::mem::swap(&mut q.origin, &mut q.destination);
            }
        }
    }
}

#[test]
fn transit_matrix_uses_the_same_entry_and_exit_as_the_street_search() {
    use viafold::{MatrixMode, MatrixRequest};
    let trip = directions::request();
    for (entry, pbf) in MAPS.into_iter().enumerate() {
        let graph = k::build_from_bytes(pbf, &[("walk.zip", GTFS)], &Default::default()).unwrap();
        let endpoints = [trip.origin, trip.destination];
        let axis = vec![
            point(entry),
            point(1 - entry),
            endpoints[entry],
            endpoints[1 - entry],
        ];
        let mut matrix = MatrixRequest {
            origins: axis.clone(),
            destinations: axis,
            mode: MatrixMode::Transit,
            date: trip.date,
            departures_s: vec![28500, 29340, 28500],
            limits: trip.limits.clone(),
            cell_budget: 4,
            sampling: Default::default(),
        };
        let saved = graph.to_bytes();
        for graph in [graph, Network::from_bytes(&saved).unwrap()] {
            let engine = Engine::new(graph).unwrap();
            for threads in [1, 4] {
                matrix.limits.threads = threads;
                matrix.cell_budget = threads * 4;
                let mut rows = vec![];
                engine
                    .matrix(&matrix, |row| {
                        rows.push(row.minutes.to_vec());
                        Ok(())
                    })
                    .unwrap();
                // Axis order is entry, exit, then the two remote terminals.
                // At 07:55 either incoming vehicle reaches its first
                // landing at 08:10. Only one side can continue across
                // in the five minutes before the 08:15 departures.
                assert_eq!(
                    rows[..8],
                    [
                        [Some(0), Some(2), Some(35), Some(35)],
                        [None, Some(0), None, Some(35)],
                        [Some(15), Some(17), Some(0), Some(35)],
                        [None, Some(15), None, Some(0)],
                        [Some(0), Some(2), Some(21), Some(21)],
                        [None, Some(0), None, Some(21)],
                        [None, None, Some(0), None],
                        [None, None, None, Some(0)],
                    ]
                );
                assert_eq!(rows[..4], rows[8..]);
            }
        }
    }
}

#[test]
fn off_street_gaps_are_paid_at_both_ends_and_checked_before_search() {
    for (entry, pbf) in MAPS.into_iter().enumerate() {
        let graph = k::build_from_bytes(pbf, &[], &Default::default()).unwrap();
        let engine = Engine::new(graph).unwrap();
        let mut q = directions::request();
        q.mode = TravelMode::Walk;
        for timed in [true, false] {
            q.policy.walk_intersections = timed;
            for reverse in [false, true] {
                q.arrive_by = reverse;
                q.origin = point(entry);
                q.destination = point(1 - entry);
                q.limits.max_snap_m = Some(12.);
                let on = engine.route(&q).unwrap().unwrap();
                // Both points are 11.1 m north of the two landings.
                q.origin = Coordinate::new(LANDINGS[entry].1, 38.9111);
                q.destination = Coordinate::new(LANDINGS[1 - entry].1, 38.9111);
                let off = engine.route(&q).unwrap().unwrap();
                let extra = (off.arrival_s - off.departure_s) - (on.arrival_s - on.departure_s);
                assert!((22..=23).contains(&extra), "paid {extra} s");
                assert!(off.snaps.iter().all(|s| (11.0..11.2).contains(&s.gap_m)));
                q.limits.max_snap_m = Some(11.);
                assert!(engine.route(&q).unwrap().is_none());
            }
        }
    }
}

#[test]
fn one_way_branch_keeps_its_connected_end_without_a_return_route() {
    let outer = Coordinate::new(-77.05, 38.911);
    let ends = [point(0), outer];
    for (entry, pbf) in MAPS.into_iter().enumerate() {
        let graph = k::build_from_bytes(pbf, &[("walk.zip", GTFS)], &Default::default()).unwrap();
        let saved = graph.to_bytes();
        for graph in [graph, Network::from_bytes(&saved).unwrap()] {
            let points = [LANDINGS[0], (outer.latitude(), outer.longitude())];
            for strategy in [
                StreetEngine::Search,
                StreetEngine::Hierarchy,
                StreetEngine::Auto,
            ] {
                let mut params = RouteParams::default();
                params.walk_speed = 3.6;
                params.max_trip_duration = 60;
                params.engine = strategy;
                let times = table(&graph, Mode::Walk, &points, &params);
                assert_eq!(times.get(entry, 1 - entry), Some(2));
                assert_eq!(times.get(1 - entry, entry), None);
            }
            let engine = Engine::new(graph).unwrap();
            let trip = directions::request();
            for forward in [true, false] {
                let i = if forward { entry } else { 1 - entry };
                let mut walk = trip.clone();
                walk.origin = ends[i];
                walk.destination = ends[1 - i];
                walk.mode = TravelMode::Walk;
                walk.limits.max_snap_m = Some(1.);
                let mut transit = trip.clone();
                // The walk is either the egress after arriving at H:1,
                // or the access to H:1 before catching the return.
                if i == 0 {
                    transit.destination = outer;
                } else {
                    transit.origin = outer;
                    transit.destination = trip.origin;
                }
                transit.limits.max_snap_m = Some(1.);
                for reverse in [false, true] {
                    for timed in [true, false] {
                        walk.arrive_by = reverse;
                        walk.policy.walk_intersections = timed;
                        let route = engine.route(&walk).unwrap();
                        assert_eq!(route.is_some(), forward, "branch from {i}");
                        if let Some(route) = route {
                            assert!((172..=174).contains(&(route.arrival_s - route.departure_s)));
                        }
                        transit.arrive_by = reverse;
                        transit.at_s = if reverse { 30605 } else { 28500 };
                        transit.policy.walk_intersections = timed;
                        let ride = engine.route(&transit).unwrap();
                        assert_eq!(ride.is_some(), forward, "station walk from {i}");
                    }
                }
            }
        }
    }
}
