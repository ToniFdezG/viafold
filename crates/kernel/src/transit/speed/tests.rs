use super::*;
use crate::{build_from_bytes, Network};

fn source() -> Network {
    build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[
            (
                "west.zip",
                include_bytes!("../../../../../tests/fixtures/pathways.zip"),
            ),
            (
                "east.zip",
                include_bytes!("../../../../../tests/fixtures/through.zip"),
            ),
        ],
        &Default::default(),
    )
    .unwrap()
}

fn rows(graph: &Network, kmh: f64, cancel: &CancelToken) -> Transfers {
    graph.at_speed(kmh, cancel).unwrap().unwrap().transfers
}

fn fresh(graph: &Network, speed: i32) -> TransferRows {
    let layer = graph.layer();
    crate::transit::walk::transfer_costs(
        layer,
        &layer.patterns_for_stop,
        graph.street(),
        speed,
        None,
        || Ok::<_, ()>(()),
    )
    .unwrap()
    .0
}

fn cold(table: &Transfers) -> usize {
    table
        .view
        .as_ref()
        .unwrap()
        .rows
        .ready
        .iter()
        .filter(|s| s.get().is_none())
        .count()
}

#[test]
fn origin_slots_match_a_dense_directory_across_partial_and_empty_blocks() {
    for len in [0, 1, 31, 32, 33, 63, 64, 65, 98, 1024] {
        for period in [1, 2, 3, 31, 32, 33, 77, 1025] {
            let timed: Vec<_> = (0..len).map(|i| (i + 1) % period == 0).collect();
            let slots = Positions::new(&timed);
            let mut next = 0;
            for (i, mark) in timed.into_iter().enumerate() {
                assert_eq!(slots.get(i), mark.then_some(next));
                next += usize::from(mark);
            }
            assert_eq!(slots.count, next);
            assert_eq!(slots.get(len), None);
            assert_eq!(slots.get(usize::MAX), None);
            assert_eq!(size_of_val(slots.blocks.as_ref()), len.div_ceil(32) * 8);
        }
    }
}

#[test]
fn materialize_only_requested_origins_and_keep_order_after_reload_and_eviction() {
    let original = source();
    for graph in [
        &original,
        &Network::from_bytes(&original.to_bytes()).unwrap(),
    ] {
        let token = CancelToken::new();
        let base = graph.to_bytes();
        let (_, data) = graph.transit_pair().unwrap();
        assert!(graph.at_speed(3.6, &token).unwrap().is_none());
        let first = rows(graph, 4.4, &token);
        let count = data.timed_origins.iter().filter(|&&m| m).count();
        assert!(count > 1);
        assert_eq!(cold(&first), count);
        let reference = fresh(graph, 1222);
        let stop = data.timed_origins.iter().position(|&x| x).unwrap();
        assert_eq!(first.row(stop), Some(reference[stop].as_slice()));
        assert_eq!(cold(&first), count - 1);
        let same = rows(graph, 4.4, &token);
        assert_eq!(cold(&same), count - 1);
        let fast = rows(graph, 7.2, &token);
        assert!(Arc::ptr_eq(
            &first.view.as_ref().unwrap().rows.positions,
            &fast.view.as_ref().unwrap().rows.positions,
        ));
        let expected = fresh(graph, 2000);
        assert_ne!(expected, reference);
        assert_eq!(fast.row(stop), Some(expected[stop].as_slice()));
        let retained = rows(graph, 4.4, &token);
        assert_eq!(cold(&retained), count - 1);
        for i in 0..history::PREVIOUS {
            let newer = rows(graph, 5.0 + i as f64 / 10.0, &token);
            newer.row(stop).unwrap();
        }
        let again = rows(graph, 4.4, &token);
        assert_eq!(cold(&again), count);
        for i in (0..graph.layer().n_stops()).rev() {
            assert_eq!(first.row(i), Some(reference[i].as_slice()));
            assert_eq!(fast.row(i), Some(expected[i].as_slice()));
            assert_eq!(again.row(i), first.row(i));
        }
        assert_eq!(cold(&same), 0);
        assert_eq!(graph.to_bytes(), base);
    }
}

fn marked(table: &Transfers) -> Vec<usize> {
    let rows = &table.view.as_ref().unwrap().rows;
    (0..table.base.len())
        .filter(|&i| rows.slot(i).is_some())
        .collect()
}

#[test]
fn cancelled_work_cannot_replace_the_last_ready_speed() {
    let graph = source();
    let token = CancelToken::new();
    let current = rows(&graph, 4.4, &token);
    let s = marked(&current)[0];
    current.row(s).unwrap();
    let stop = CancelToken::new();
    let next = rows(&graph, 7.2, &stop);
    stop.cancel();
    assert!(matches!(
        graph.at_speed(7.2, &stop),
        Err(crate::RouteError::Cancelled)
    ));
    assert!(next.row(s).is_none());
    assert_eq!(cold(&next), marked(&next).len());
    let again = rows(&graph, 4.4, &token);
    assert!(Arc::ptr_eq(
        &again.view.as_ref().unwrap().rows,
        &current.view.as_ref().unwrap().rows
    ));
    let live = rows(&graph, 7.2, &token);
    assert_eq!(live.row(s), Some(fresh(&graph, 2000)[s].as_slice()));
    assert_eq!(cold(&next) + 1, marked(&next).len());
}

#[test]
fn waiting_has_its_own_deadline_and_cached_reads_do_not_queue() {
    let graph = source();
    let token = CancelToken::new();
    let current = rows(&graph, 4.4, &token);
    let ids = marked(&current);
    let result = current.row(ids[0]).unwrap();
    let view = current.view.as_ref().unwrap();
    let slot = view.rows.slot(ids[1]).unwrap();
    let guard = view.work.acquire(&token, slot).unwrap();
    assert_eq!(current.row(ids[0]), Some(result));
    let short = CancelToken::with_deadline(std::time::Instant::now() + Duration::from_millis(20));
    let waiting = rows(&graph, 4.4, &short);
    assert!(waiting.row(ids[1]).is_none());
    assert!(short.is_cancelled());
    assert!(slot.get().is_none());
    drop(guard);
    assert!(current.row(ids[1]).is_some());
}

#[test]
fn concurrent_misses_for_one_speed_share_the_completed_rows_and_release_scratch() {
    use std::sync::Barrier;
    let graph = source();
    let token = CancelToken::new();
    let table = rows(&graph, 4.4, &token);
    let view = table.view.as_ref().unwrap();
    let workspace = Arc::downgrade(&view.work);
    let cache = view.cache.clone();
    let barrier = Barrier::new(8);
    let expected = fresh(&graph, 1222);
    std::thread::scope(|scope| {
        for k in 0..8 {
            let b = &barrier;
            let source = &graph;
            let reference = &expected;
            scope.spawn(move || {
                let reader = rows(source, 4.4, &CancelToken::new());
                b.wait();
                assert!(Arc::ptr_eq(&reader.view.as_ref().unwrap().rows, &view.rows));
                for j in 0..reference.len() {
                    let i = (j + k) % reference.len();
                    assert_eq!(reader.row(i), Some(reference[i].as_slice()));
                }
            });
        }
    });
    assert_eq!(cold(&table), 0);
    drop(table);
    assert!(workspace.upgrade().is_none());
    assert_eq!(cache.state.lock().unwrap().history.len(), 1);
    let reopened = rows(&graph, 4.4, &token);
    assert_eq!(cold(&reopened), 0);
    for (i, row) in expected.iter().enumerate() {
        assert_eq!(reopened.row(i), Some(row.as_slice()));
    }
    assert!(reopened
        .view
        .as_ref()
        .unwrap()
        .work
        .state
        .lock()
        .unwrap()
        .builder
        .is_none());
}

#[test]
fn one_ride_matrix_does_not_prepare_a_station_row() {
    for priced in [false, true] {
        check_final_transfer(priced);
    }
}

fn check_final_transfer(priced: bool) {
    let graph = if priced {
        build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "station.zip",
                include_bytes!("../../../../../tests/fixtures/pathways.zip"),
            )],
            &Default::default(),
        )
        .unwrap()
    } else {
        source()
    };
    let table = rows(&graph, 4.4, &CancelToken::new());
    let count = cold(&table);
    let mut params = crate::TransitParams {
        date: 20260715,
        departure_time: 28500,
        time_window: 1,
        walk_speed: 4.4,
        max_walk_time: 5,
        max_rides: 1,
        fare_structure: priced.then(|| {
            std::sync::Arc::new(crate::setup_fare_structure(&graph, 2.50, "GENERIC").unwrap())
        }),
        seed: Some(5),
        ..Default::default()
    };
    let run = |p: &crate::TransitParams| {
        crate::transit_travel_time_matrix(&graph, &[(38.9, -77.05)], &[(38.91, -77.03)], p).unwrap()
    };
    run(&params);
    assert_eq!(cold(&table), count);
    params.max_rides = 2;
    run(&params);
    assert!(cold(&table) < count);
}

#[test]
fn terminal_rides_leave_unused_transfer_rows_cold() {
    let graph = build_from_bytes(
        include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "line.zip",
            include_bytes!("../../../../../tests/fixtures/pathways.zip"),
        )],
        &Default::default(),
    )
    .unwrap();
    let table = rows(&graph, 4.4, &CancelToken::new());
    let count = cold(&table);
    let ride = |from, departure_time| {
        let p = crate::TripOptionsParams {
            date: 20260715,
            departure_time,
            transit_modes: crate::TransitMode::ALL.to_vec(),
            walk_speed: 4.4,
            max_walk_time: 5,
            max_trip_duration: 60,
            time_window: 1,
            max_rides: 2,
            ..Default::default()
        };
        let out = crate::trip_options(&graph, &[from], &[(38.91, -77.03)], &p).unwrap();
        assert_eq!(out[0][0].arrival_s, 30608);
        out[0][0].transfers
    };
    assert_eq!(ride((38.905, -77.04), 29400), 0);
    assert_eq!(cold(&table), count, "no boarding beyond the last platform");
    assert_eq!(ride((38.9, -77.05), 28500), 1);
    assert!(
        cold(&table) < count,
        "a real connection still requires its exact row"
    );
}

#[test]
fn cold_transfer_decisions_match_eager_rows_at_both_ends_of_a_journey() {
    use crate::{
        journey_times, trip_options, JourneyWindow, PathwayTiming, TimingPolicy, TransitMode,
        TripOptionsParams,
    };
    let from = [(38.9, -77.05), (38.905, -77.04), (38.9, -77.05)];
    let to = [(38.91, -77.03), (38.91, -77.03), (38.905, -77.04)];
    let windows: Vec<_> = [30606, 30607, 30608, 30609, 31207, 31208]
        .into_iter()
        .flat_map(|deadline_s| {
            [false, true].map(|arrive_by| JourneyWindow {
                start_s: 28500,
                deadline_s,
                arrive_by,
            })
        })
        .collect();
    for feed in [
        include_bytes!("../../../../../tests/fixtures/pathways.zip").as_slice(),
        include_bytes!("../../../../../tests/fixtures/station_clock.zip"),
        include_bytes!("../../../../../tests/fixtures/station_change.zip"),
    ] {
        let bytes = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[("station.zip", feed)],
            &Default::default(),
        )
        .unwrap()
        .to_bytes();
        let eager = Network::from_bytes(&bytes).unwrap();
        for (rate, speed, gates) in [
            (PathwayTiming::PerStep, 4.5, false),
            (PathwayTiming::Otp, 3.6, true),
            (PathwayTiming::WalkSpeed, 5.4, false),
        ] {
            let p = TripOptionsParams {
                date: 20260715,
                departure_time: 28500,
                time_window: 1,
                transit_modes: TransitMode::ALL.to_vec(),
                max_walk_time: 5,
                max_rides: 3,
                max_trip_duration: 60,
                n_threads: 2,
                walk_speed: speed,
                timing: TimingPolicy {
                    pathway_timing: rate,
                    exact_entrances: gates,
                    walk_intersections: gates,
                    slack_after_minimum: gates,
                    ..Default::default()
                },
                ..Default::default()
            };
            let all = eager
                .at_pathway_speed(speed, rate, &p.cancel)
                .unwrap()
                .unwrap()
                .transfers;
            for stop in marked(&all) {
                assert!(all.row(stop).is_some());
                assert!(all.unpriced_bounds(stop).is_none());
            }
            assert_eq!(cold(&all), 0);
            let lazy = || Network::from_bytes(&bytes).unwrap();
            assert_eq!(
                trip_options(&lazy(), &from, &to, &p).unwrap(),
                trip_options(&eager, &from, &to, &p).unwrap()
            );
            assert_eq!(
                journey_times(&lazy(), &from, &to, &windows, &p).unwrap(),
                journey_times(&eager, &from, &to, &windows, &p).unwrap()
            );
        }
    }
}

#[test]
fn calendar_and_prediction_copies_can_fill_a_shared_workspace_in_any_order() {
    let graph = source();
    // Both feeds cancel service on the 16th. Check the exception separately.
    let closed = crate::calendar_window(&graph, 20260715, &[(20260716, 86400)], 144000).unwrap();
    assert_eq!(
        closed.network().layer().n_patterns(),
        graph.layer().n_patterns()
    );
    let window = crate::calendar_window(&graph, 20260714, &[(20260715, 86400)], 144000).unwrap();
    let prediction = crate::apply_trip_updates(
        &graph,
        "west",
        20260715,
        &[crate::TripUpdate {
            trip: "A:1".into(),
            delay_s: Some(180),
            ..Default::default()
        }],
    )
    .unwrap();
    let token = CancelToken::new();
    let table = rows(&graph, 4.4, &token);
    let ids = marked(&table);
    table.row(ids[0]).unwrap();
    for other in [window.network(), &prediction] {
        assert!(other.layer().n_patterns() > graph.layer().n_patterns());
        let next = rows(other, 4.4, &token);
        let reference = fresh(other, 1222);
        for (i, expected) in reference.iter().enumerate() {
            assert_eq!(next.row(i), Some(expected.as_slice()));
            assert_eq!(table.row(i), next.row(i));
        }
    }
    assert_eq!(cold(&table), 0);
}

#[test]
fn lower_rows_keep_every_directed_transfer_at_every_clock() {
    use crate::PathwayTiming::{Otp, PerStep, WalkSpeed};
    let token = CancelToken::new();
    let mut verified = 0;
    let mut strict = 0;
    for feed in [
        include_bytes!("../../../../../tests/fixtures/pathways.zip").as_slice(),
        include_bytes!("../../../../../tests/fixtures/station_clock.zip"),
        include_bytes!("../../../../../tests/fixtures/indoor.zip"),
    ] {
        let graph = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[("station.zip", feed)],
            &Default::default(),
        )
        .unwrap();
        let data = graph.to_bytes();
        for net in [&graph, &Network::from_bytes(&data).unwrap()] {
            for timing in [PerStep, WalkSpeed, Otp] {
                for speed in [1.8, 3.7, 4.4, 7.2] {
                    let table = net
                        .at_pathway_speed(speed, timing, &token)
                        .unwrap()
                        .unwrap()
                        .transfers;
                    let count = cold(&table);
                    for i in 0..table.base.len() {
                        assert!(table.lower_bound_row(i).is_some());
                    }
                    assert_eq!(cold(&table), count);
                    assert!(table.common_lower_bounds());
                    for i in 0..table.base.len() {
                        let lower = table.lower_bound_row(i).unwrap();
                        let exact = table.row(i).unwrap();
                        for &(stop, time) in exact {
                            let &(_, optimistic) = lower.iter().find(|&&(s, _)| s == stop).unwrap();
                            assert!(optimistic <= time);
                            verified += 1;
                            strict += usize::from(optimistic < time);
                        }
                    }
                }
            }
            assert_eq!(net.to_bytes(), data);
        }
    }
    assert!(verified > 0 && strict > 0);
}

#[test]
fn exhausted_directory_or_row_budget_uses_exact_rows_without_truncation() {
    for budget in [0, 1] {
        let graph = source();
        let token = CancelToken::new();
        let table = rows(&graph, 4.4, &token);
        let view = table.view.as_ref().unwrap();
        let n = view.rows.ready.len();
        view.cache
            .lower
            .set(lower::Lower::new(n, budget * n * size_of::<lower::Slot>()))
            .unwrap();
        let reference = fresh(&graph, 1222);
        for (i, row) in reference.iter().enumerate() {
            assert_eq!(table.lower_bound_row(i), Some(row.as_slice()));
        }
        assert!(!table.common_lower_bounds());
        assert_eq!(cold(&table), 0);
    }
}

#[test]
fn cancellation_does_not_publish_partial_bounds_or_wait_for_complete_rows() {
    let graph = source();
    let token = CancelToken::new();
    let table = rows(&graph, 4.4, &token);
    let ids = marked(&table);
    let view = table.view.as_ref().unwrap();
    let first = table.lower_bound_row(ids[0]).unwrap();
    let hold = view
        .work
        .acquire(&token, view.rows.slot(ids[0]).unwrap())
        .unwrap();
    let short = CancelToken::with_deadline(std::time::Instant::now() + Duration::from_millis(20));
    let faster = rows(&graph, 6.1, &short);
    assert!(std::ptr::eq(faster.lower_bound_row(ids[0]).unwrap(), first));
    assert!(faster.lower_bound_row(ids[1]).is_none());
    assert!(short.is_cancelled());
    drop(hold);
    assert!(table.lower_bound_row(ids[1]).is_some());
    assert_eq!(cold(&table), ids.len());
    assert_eq!(cold(&faster), ids.len());
}

#[test]
fn keep_small_timed_rows_between_walking_profiles() {
    let graph = source();
    let token = CancelToken::new();
    let initial = graph.to_bytes();
    let mut readers = Vec::new();
    for kmh in [4.4, 5.4, 7.2] {
        let t = rows(&graph, kmh, &token);
        let id = marked(&t)[0];
        let reference = fresh(&graph, t.rate().unwrap().mms);
        assert_eq!(t.row(id), Some(reference[id].as_slice()));
        readers.push((kmh, t, id));
    }
    for (kmh, original, stop) in &readers {
        let next = rows(&graph, *kmh, &token);
        assert_eq!(cold(&next), cold(original));
        assert!(std::ptr::eq(
            next.row(*stop).unwrap(),
            original.row(*stop).unwrap()
        ));
    }
    let reloaded = Network::from_bytes(&graph.to_bytes()).unwrap();
    let t = rows(&reloaded, 5.4, &token);
    assert_eq!(cold(&t), marked(&t).len());
    assert_eq!(graph.to_bytes(), initial);
}

#[test]
fn fractional_profiles_with_the_same_integer_speed_never_mix() {
    use crate::PathwayTiming::{Otp, WalkSpeed};
    let graph = source();
    let token = CancelToken::new();
    let view = |kmh, timing| {
        graph
            .at_pathway_speed(kmh, timing, &token)
            .unwrap()
            .unwrap()
            .transfers
    };
    let a = view(4.5, Otp);
    let stop = marked(&a)[0];
    let missing = cold(&a) - 1;
    a.row(stop).unwrap();
    let b = view(4.5001, Otp);
    b.row(stop).unwrap();
    let c = view(4.5, WalkSpeed);
    assert_eq!(a.rate().unwrap().mms, b.rate().unwrap().mms);
    assert_ne!(a.rate(), b.rate());
    assert_ne!(a.rate(), c.rate());
    c.row(stop).unwrap();
    for (kmh, clock) in [(4.5, Otp), (4.5001, Otp), (4.5, WalkSpeed)] {
        let saved = view(kmh, clock);
        assert_eq!(cold(&saved), missing);
        let reset = Network::from_bytes(&graph.to_bytes()).unwrap();
        let other = reset
            .at_pathway_speed(kmh, clock, &token)
            .unwrap()
            .unwrap()
            .transfers;
        for i in 0..graph.layer().n_stops() {
            assert_eq!(saved.row(i), other.row(i));
        }
    }
}

#[test]
fn different_clocks_share_one_workspace_and_keep_their_own_results() {
    let source = source();
    let data = source.to_bytes();
    let speeds = [4.4, 5.4, 6.3, 7.2, 4.4, 5.4, 6.3, 7.2];
    let barrier = std::sync::Barrier::new(speeds.len());
    let first = rows(&source, speeds[0], &CancelToken::new());
    let saved = Arc::downgrade(&first.view.as_ref().unwrap().work);
    std::thread::scope(|s| {
        for (n, kmh) in speeds.into_iter().enumerate() {
            let graph = &source;
            let wait = &barrier;
            let original = &data;
            let work = &saved;
            s.spawn(move || {
                let token = CancelToken::new();
                let actual = rows(graph, kmh, &token);
                wait.wait();
                let reference = fresh(
                    &Network::from_bytes(original).unwrap(),
                    actual.rate().unwrap().mms,
                );
                assert!(Arc::ptr_eq(
                    &actual.view.as_ref().unwrap().work,
                    &work.upgrade().unwrap()
                ));
                for j in 0..reference.len() {
                    let i = (j + n) % reference.len();
                    assert_eq!(actual.row(i), Some(reference[i].as_slice()));
                }
                let again = rows(graph, kmh, &token);
                for (i, row) in reference.iter().enumerate().rev() {
                    assert_eq!(again.row(i), Some(row.as_slice()));
                }
            });
        }
    });
    drop(first);
    assert!(saved.upgrade().is_none());
    assert_eq!(source.to_bytes(), data);
}
