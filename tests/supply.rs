//! Service statistics are independent of passenger search and street access.
use viafold::kernel::{
    self as k, Network, RouteError, ServiceGrid, SupplyBy, SupplyParams, TripUpdate,
    VehiclesParams, transit_supply, transit_vehicles,
};

const DAY: u32 = 20260715;
const FLEET: &[u8] = include_bytes!("fixtures/fleet.zip");
const THROUGH: &[u8] = include_bytes!("fixtures/through.zip");

fn network(files: &[(&str, &[u8])]) -> Network {
    k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        files,
        &Default::default(),
    )
    .unwrap()
}

fn one(feed: &[u8]) -> Network {
    network(&[("op.zip", feed)])
}

#[test]
fn explicit_through_trips_use_one_vehicle_only_when_feasible() {
    for (bytes, expected) in [
        (THROUGH, 3),
        (include_bytes!("fixtures/reboard.zip").as_slice(), 4),
    ] {
        let graph = one(bytes);
        let mut ids = Vec::new();
        let stats = transit_vehicles(&graph, DAY, &Default::default(), |r| {
            ids.push((r.trip, r.vehicle, r.order, r.to));
            Ok(())
        })
        .unwrap()
        .rows;
        assert_eq!(ids[0].3, "H:1");
        assert_eq!(stats.last().unwrap().vehicles, expected);
        assert_eq!(ids[1].1 == ids[2].1, expected == 3);
        assert_eq!(ids[2].2, if expected == 3 { 2 } else { 1 });
    }
    let base = one(THROUGH);
    for (delay, expected) in [(Some(180), 3), (Some(181), 4), (None, 3)] {
        let update = TripUpdate {
            trip: "A:2".into(),
            delay_s: delay,
            cancelled: delay.is_none(),
            ..Default::default()
        };
        let graph = k::apply_trip_updates(&base, "op", DAY, &[update]).unwrap();
        let stats = transit_vehicles(&graph, DAY, &Default::default(), |_| Ok(()))
            .unwrap()
            .rows;
        let total = stats.last().unwrap();
        assert_eq!(total.vehicles, expected);
        assert_eq!(total.trips, if delay.is_some() { 4 } else { 3 });
    }
}

#[test]
fn block_conflicts_terminal_radius_and_layover_affect_distinct_counts() {
    let source = one(FLEET);
    let reload = Network::from_bytes(&source.to_bytes()).unwrap();
    for graph in [&source, &reload] {
        for (radius, turn, vehicles, idle) in [
            (0., 60, 4, 360),
            (32., 60, 4, 360),
            (35., 60, 3, 420),
            (40., 61, 5, 300),
        ] {
            let mut params = VehiclesParams::default();
            params.grid = Some(ServiceGrid {
                start_s: 28800,
                end_s: 32400,
                step_s: 300,
            });
            params.layover_s = turn;
            params.terminal_radius_m = radius;
            let mut runs = Vec::new();
            let rows = transit_vehicles(graph, DAY, &params, |r| {
                runs.push(r);
                Ok(())
            })
            .unwrap()
            .rows;
            let all = rows.last().unwrap();
            assert_eq!(runs.len(), 6);
            assert_eq!(runs[0].trip, "T1");
            assert_eq!(runs[0].block, Some("run:1"));
            assert_eq!(runs[0].vehicle, runs[2].vehicle);
            assert_ne!(runs[0].vehicle, runs[1].vehicle);
            assert_eq!(
                (all.vehicles, all.conflicts, all.idle_s),
                (vehicles, 1, idle)
            );
            assert_eq!(
                (all.peak, all.peak_s, all.running_s),
                (2, Some(29100), 4320)
            );
            assert_eq!(all.in_service, [1, 2, 1, 2, 2, 2, 1, 1, 0, 1, 1, 1]);
            assert_eq!(
                rows[..2].iter().map(|r| r.vehicles).sum::<u32>(),
                vehicles + 1
            );
            assert_eq!(
                rows[..2].iter().map(|r| r.running_s).sum::<u64>(),
                all.running_s
            );
        }
    }
}

#[test]
fn bands_preserve_input_indices_opposite_directions_and_weights() {
    let graph = one(FLEET);
    let mut params = SupplyParams::default();
    let rows = transit_supply(&graph, DAY, &params).unwrap().rows;
    let r1 = rows
        .iter()
        .find(|r| r.route == "R1" && r.direction == Some(0))
        .unwrap();
    assert_eq!(r1.feed, Some("op"));
    assert_eq!(r1.running_s, [420., 600., 720.]);
    assert_eq!(r1.mean_headway_s, Some(990.));
    assert_eq!(r1.max_headway_s, Some(1680));
    assert_eq!(
        (r1.cycle_s, r1.assumed_return, r1.vehicles),
        (Some(2640.), Some(false), Some(3))
    );
    assert!(r1.mean_distance_m.is_some_and(|d| d > 900.));
    params.by = SupplyBy::Route;
    params.time_bands = vec![(29100, 29400), (28800, 29100), (0, 1)];
    let rows = transit_supply(&graph, DAY, &params).unwrap().rows;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].band, rows[0].first_s, rows[0].trips),
        (0, 29100, 1)
    );
    assert_eq!(
        (rows[1].band, rows[1].first_s, rows[1].trips),
        (1, 28800, 1)
    );
    assert!(
        rows.iter().all(|r| r.mean_headway_s.is_none()
            && r.max_headway_s.is_none()
            && r.cycle_s.is_none())
    );
    params.by = SupplyBy::Pattern;
    params.time_bands.clear();
    let rows = transit_supply(&graph, DAY, &params).unwrap().rows;
    assert_eq!(rows.iter().map(|r| r.trips).sum::<u32>(), 6);
    assert!(
        rows.iter()
            .all(|r| r.pattern.is_some() && r.assumed_return == Some(true))
    );
}

#[test]
fn the_same_ids_in_another_feed_never_share_a_vehicle_or_a_summary() {
    let graph = network(&[("a.zip", FLEET), ("b.zip", FLEET)]);
    let totals = transit_vehicles(&graph, DAY, &Default::default(), |_| Ok(()))
        .unwrap()
        .rows;
    assert_eq!(totals.len(), 5);
    assert_eq!(totals.last().unwrap().vehicles, 8);
    assert_eq!(totals.last().unwrap().conflicts, 2);
    let mut p = SupplyParams::default();
    let rows = transit_supply(&graph, DAY, &p).unwrap().rows;
    assert_eq!(rows.len(), 6);
    p.routes = Some(
        graph
            .transit()
            .unwrap()
            .include_routes(&[("a", "R2")])
            .unwrap(),
    );
    let selected = transit_supply(&graph, DAY, &p).unwrap().rows;
    assert_eq!(selected.len(), 1);
    assert_eq!(
        (selected[0].feed, selected[0].route, selected[0].trips),
        (Some("a"), "R2", 1)
    );
    let mut v = VehiclesParams::default();
    v.routes = p.routes;
    let stats = transit_vehicles(&graph, DAY, &v, |r| {
        assert_eq!(r.order, 1);
        Ok(())
    })
    .unwrap()
    .rows;
    assert_eq!((stats.len(), stats[1].vehicles, stats[1].idle_s), (2, 1, 0));
}

#[test]
fn frequency_offsets_exactness_and_overlaps_survive_clipping() {
    let exact = one(include_bytes!("fixtures/frequency_dwell.zip"));
    let mut p = SupplyParams::default();
    let rows = transit_supply(&exact, DAY, &p).unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].first_s, rows[0].last_s, rows[0].estimated),
        (28800, 29100, 0)
    );
    assert_eq!(rows[0].running_s, [600.; 3]);
    let dense = one(include_bytes!("fixtures/dense_frequency.zip"));
    let full = transit_supply(&dense, DAY, &p).unwrap().rows;
    assert_eq!((full[0].trips, full[0].max_headway_s), (172800, Some(1)));
    assert_eq!(full[0].mean_headway_s, Some(86399. / 172799.));
    p.time_bands = vec![(0, 1), (86399, 86400), (86400, 86401)];
    let ends = transit_supply(&dense, DAY, &p).unwrap().rows;
    assert_eq!(ends.len(), 2);
    for row in ends {
        assert_eq!(
            (row.trips, row.max_headway_s, row.vehicles),
            (2, Some(0), None)
        );
    }
    let headways = one(include_bytes!("fixtures/headways.zip"));
    p.time_bands = vec![(14400, 18000), (25200, 36000), (77400, 77460)];
    p.routes = Some(
        headways
            .transit()
            .unwrap()
            .include_routes(&[("op", "R1")])
            .unwrap(),
    );
    let bands = transit_supply(&headways, DAY, &p).unwrap().rows;
    assert_eq!(
        bands.iter().map(|r| r.trips).collect::<Vec<_>>(),
        [47, 36, 1]
    );
    assert!(
        bands
            .iter()
            .all(|r| r.headway_only == r.trips && r.estimated == r.trips)
    );
    assert_eq!(bands[0].running_s, [600., 600., 1800.]);
    let mut v = VehiclesParams::default();
    v.routes = p.routes;
    let mut prior = None;
    let stats = transit_vehicles(&headways, DAY, &v, |r| {
        assert!(r.headway_only && r.estimated);
        assert!(prior.is_none_or(|t| t <= r.departure_s));
        prior = Some(r.departure_s);
        Ok(())
    })
    .unwrap()
    .rows;
    let all = stats.last().unwrap();
    assert_eq!(
        (all.headway_only, all.trips, all.running_s),
        (84, 84, 68400)
    );
}

#[test]
fn night_service_counts_the_original_day_and_no_departures_on_saturday() {
    let g = one(include_bytes!("fixtures/night.zip"));
    let p = SupplyParams::default();
    let rows = transit_supply(&g, 20260717, &p).unwrap().rows;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.end_s == 90000 && r.first_s >= 86400));
    assert!(transit_supply(&g, 20260718, &p).unwrap().rows.is_empty());
    let mut v = VehiclesParams::default();
    v.grid = Some(ServiceGrid {
        start_s: 86399,
        end_s: 87001,
        step_s: 300,
    });
    let friday = transit_vehicles(&g, 20260717, &v, |_| Ok(())).unwrap().rows;
    assert_eq!(friday.last().unwrap().in_service, [0, 1, 1]);
    let empty = transit_vehicles(&g, 20260718, &v, |_| unreachable!())
        .unwrap()
        .rows;
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].peak_s, None);
    assert_eq!(empty[0].in_service, [0; 3]);
}

#[test]
fn a_branch_does_not_duplicate_a_vehicle_and_filters_do_not_dangle() {
    let g = one(include_bytes!("fixtures/split.zip"));
    let stats = transit_vehicles(&g, DAY, &Default::default(), |r| {
        assert_eq!(r.linked, r.trip == "C:1");
        Ok(())
    })
    .unwrap()
    .rows;
    assert_eq!(stats.last().unwrap().linked, 1);
    let mut v = VehiclesParams::default();
    v.routes = Some(
        g.transit()
            .unwrap()
            .include_routes(&[("op", "L:1")])
            .unwrap(),
    );
    let one = transit_vehicles(&g, DAY, &v, |_| Ok(())).unwrap().rows;
    assert_eq!(one.last().unwrap().linked, 0);
}

#[test]
fn validation_limits_and_cancellation_never_succeed_as_an_empty_result() {
    let g = one(FLEET);
    let mut v = VehiclesParams::default();
    let mut p = SupplyParams::default();
    for radius in [f64::NAN, -0.01, f64::INFINITY] {
        v.terminal_radius_m = radius;
        assert!(transit_vehicles(&g, DAY, &v, |_| unreachable!()).is_err());
    }
    v.terminal_radius_m = 0.;
    for (a, b, step) in [
        (0, 1, 0),
        (2, 2, 1),
        (i32::MIN, i32::MAX, 1),
        (0, 333334, 1),
    ] {
        v.grid = Some(ServiceGrid {
            start_s: a,
            end_s: b,
            step_s: step,
        });
        assert!(transit_vehicles(&g, DAY, &v, |_| unreachable!()).is_err());
    }
    v.grid = None;
    for bands in [vec![(1, 1)], vec![(5, 10), (4, 6)]] {
        p.time_bands = bands;
        assert!(transit_supply(&g, DAY, &p).is_err());
    }
    p.time_bands.clear();
    assert!(transit_supply(&g, 20260229, &p).is_err());
    assert!(transit_supply(&network(&[]), DAY, &p).is_err());
    p.cancel.cancel();
    assert_eq!(transit_supply(&g, DAY, &p), Err(RouteError::Cancelled));
    let err = RouteError::Invalid("closed".into());
    assert_eq!(
        transit_vehicles(&g, DAY, &v, |_| Err(err.clone())),
        Err(err)
    );
    let mut emitted = 0;
    assert_eq!(
        transit_vehicles(&g, DAY, &v, |_| {
            emitted += 1;
            v.cancel.cancel();
            Ok(())
        }),
        Err(RouteError::Cancelled)
    );
    assert_eq!(emitted, 1);
}

#[test]
fn single_calls_are_visible_but_never_create_negative_work() {
    let g = one(include_bytes!("fixtures/single_call.zip"));
    let p = SupplyParams::default();
    let service = transit_supply(&g, DAY, &p).unwrap();
    assert_eq!(service.excluded_single_calls, 1);
    assert_eq!(service.rows.iter().map(|r| r.trips).sum::<u32>(), 2);
    let fleet = transit_vehicles(&g, DAY, &Default::default(), |r| {
        assert!(r.departure_s <= r.arrival_s);
        Ok(())
    })
    .unwrap();
    assert_eq!(fleet.excluded_single_calls, 1);
    assert_eq!(fleet.rows.last().unwrap().running_s, 1500);
}

#[test]
fn an_instant_run_is_reported_and_can_turn_before_a_simultaneous_start() {
    let g = one(include_bytes!("fixtures/instant.zip"));
    let service = transit_supply(&g, DAY, &Default::default()).unwrap();
    let turn = service
        .rows
        .iter()
        .find(|r| r.direction == Some(1))
        .unwrap();
    assert_eq!(turn.zero_duration, 1);
    assert_eq!((turn.vehicle_hours, turn.speed_kmh), (0., None));
    for (layover, vehicles) in [(0, 2), (1, 3)] {
        let mut p = VehiclesParams::default();
        p.layover_s = layover;
        let mut events = Vec::new();
        let stats = transit_vehicles(&g, DAY, &p, |r| {
            events.push(r);
            Ok(())
        })
        .unwrap();
        assert_eq!(events[0].trip, "Turn");
        let all = stats.rows.last().unwrap();
        assert_eq!(
            (all.vehicles, all.zero_duration, all.peak, all.peak_s),
            (vehicles, 1, 1, Some(28800))
        );
    }
}

#[test]
fn dense_peaks_match_two_overlapping_periods_without_sampling() {
    let g = one(include_bytes!("fixtures/dense_frequency.zip"));
    let mut count = 0;
    let stats = transit_vehicles(&g, DAY, &Default::default(), |r| {
        assert_eq!((r.departure_s, r.order), (count / 2, 1));
        count += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(count, 172800);
    for row in stats.rows {
        assert_eq!(
            (row.peak, row.peak_s, row.vehicles),
            (1200, Some(599), 172800)
        );
        assert!(row.in_service.is_empty());
    }
}

#[test]
fn pattern_lengths_share_only_the_same_geometry_and_never_enter_snapshots() {
    use k::{StretchTimes, TransitModification as Change};
    let base = one(include_bytes!("fixtures/fixture.zip"));
    let before = base.to_bytes();
    let p = SupplyParams::default();
    let rows = std::thread::scope(|scope| {
        let first = scope.spawn(|| transit_supply(&base, DAY, &p).unwrap());
        let again = transit_supply(&base, DAY, &p).unwrap();
        assert_eq!(first.join().unwrap(), again);
        again.rows
    });
    let r1 = |r: &k::SupplyRow| r.route == "R1";
    let length = rows
        .iter()
        .find(|r| r1(r))
        .unwrap()
        .mean_distance_m
        .unwrap();
    let changed = k::apply_transit_scenario(
        &base,
        &[Change::reroute(
            ["R1"],
            "op:A",
            "op:X",
            ["op:B"],
            StretchTimes::Times(vec![500, 500]),
        )],
    )
    .unwrap();
    let adjusted = transit_supply(&changed, DAY, &p).unwrap();
    let new = adjusted.rows.iter().find(|r| r1(r)).unwrap();
    assert!(new.mean_distance_m.unwrap() > length * 2.);
    assert_eq!(before, base.to_bytes());
    assert_eq!(transit_supply(&base, DAY, &p).unwrap().rows, rows);
    let restored = Network::from_bytes(&changed.to_bytes()).unwrap();
    assert_eq!(transit_supply(&restored, DAY, &p).unwrap(), adjusted);
}
