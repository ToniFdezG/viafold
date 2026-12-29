//! Second-resolution clocks must be the same as the full itinerary search.
use viafold::kernel::{self as k, BuildOptions};
use viafold::{
    Engine, JourneyCell, JourneyDuration, JourneyMatrixRequest, RouteRequest, TravelMode,
};

#[path = "journey_matrix/walk_ties.rs"]
mod walk_ties;

fn network(file: &[u8]) -> Engine {
    let base = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("line.zip", file)],
        &BuildOptions::default(),
    )
    .unwrap();
    Engine::new(k::Network::from_bytes(&base.to_bytes()).unwrap()).unwrap()
}
fn query() -> JourneyMatrixRequest {
    serde_json::from_str(
        r#"{
        "origins":[[-77.05,38.9],[-77.04,38.905]],
        "destinations":[[-77.04,38.905],[-77.03,38.91],[0,0]],
        "at_s":[28500,28738,28739,28500],"date":20260715,
        "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"threads":2}
    }"#,
    )
    .unwrap()
}

fn run(net: &Engine, q: &JourneyMatrixRequest) -> Vec<Vec<JourneyCell>> {
    let mut rows = vec![];
    net.journey_matrix(q, |r| {
        assert_eq!(r.origin, rows.len() / q.at_s.len());
        assert_eq!(r.sample, rows.len() % q.at_s.len());
        assert_eq!(r.at_s, q.at_s[r.sample]);
        assert_eq!(r.arrive_by, q.arrive_by);
        assert_eq!(r.cells.len(), q.destinations.len());
        rows.push(r.cells.to_vec());
        Ok(())
    })
    .unwrap();
    assert_eq!(rows.len(), q.origins.len() * q.at_s.len());
    let mut count = 0;
    net.journey_durations(q, |r| {
        let i = count / q.at_s.len();
        let k = count % q.at_s.len();
        assert_eq!(
            (r.origin, r.sample, r.at_s, r.arrive_by),
            (i, k, q.at_s[k], q.arrive_by)
        );
        assert_eq!(r.cells.len(), q.destinations.len());
        for (j, (&short, &full)) in r.cells.iter().zip(&rows[count]).enumerate() {
            let expected = match full {
                JourneyCell::Found {
                    departure_s,
                    arrival_s,
                    estimated,
                    ..
                } => JourneyDuration::Found {
                    duration_s: arrival_s - departure_s,
                    estimated,
                },
                JourneyCell::Unreachable => JourneyDuration::Unreachable,
                JourneyCell::EstimatesRequired => JourneyDuration::EstimatesRequired,
            };
            assert_eq!(short, expected, "origin {i} destination {j} sample {k}");
        }
        count += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(count, rows.len());
    rows
}

fn verify(net: &Engine, q: &JourneyMatrixRequest) {
    let rows = run(net, q);
    for (i, &origin) in q.origins.iter().enumerate() {
        for (sample, &at_s) in q.at_s.iter().enumerate() {
            let row = &rows[i * q.at_s.len() + sample];
            for (j, &destination) in q.destinations.iter().enumerate() {
                let single = RouteRequest {
                    mode: q.mode,
                    date: q.date,
                    origin,
                    destination,
                    at_s,
                    arrive_by: q.arrive_by,
                    allow_estimates: q.allow_estimates,
                    policy: q.policy.clone(),
                    limits: q.limits.clone(),
                };
                let expected = match net.route(&single) {
                    Ok(Some(c)) => JourneyCell::Found {
                        departure_s: c.departure_s,
                        arrival_s: c.arrival_s,
                        duration_s: c.arrival_s - c.departure_s,
                        walking_s: c.journey.walking_seconds.unwrap() as u32,
                        boardings: c.journey.boardings,
                        estimated: c.estimated,
                    },
                    Ok(None) => JourneyCell::Unreachable,
                    Err(m) if m.contains("only estimated") => JourneyCell::EstimatesRequired,
                    Err(m) => panic!("{m}"),
                };
                assert_eq!(row[j], expected, "origin {i} destination {j} clock {at_s}");
            }
        }
    }
}

#[test]
fn entrance_clocks_distinguish_exact_points_even_when_their_street_splits_match() {
    use viafold::Coordinate;
    let net = network(include_bytes!("fixtures/station_entrances.zip"));
    let from = Coordinate::new(-77.04960031, 38.90012073);
    let to = Coordinate::new(-77.03050031, 38.90987133);
    let nearby = |p: Coordinate| Coordinate::new(p.longitude().next_up(), p.latitude());
    let mut q = query();
    for arrive_by in [false, true] {
        q.arrive_by = arrive_by;
        q.at_s = if arrive_by {
            vec![30606, 30607, 30608]
        } else {
            vec![28723, 28724, 28725]
        };
        for (exact, inside, threads) in [
            (false, true, 1),
            (true, true, 2),
            (true, false, 1),
            (true, true, 2),
        ] {
            q.policy.exact_entrances = exact;
            q.limits.threads = threads;
            q.origins = vec![if inside { from } else { nearby(from) }, to];
            q.destinations = vec![if inside { to } else { nearby(to) }, from];
            verify(&net, &q);
            assert_eq!(
                matches!(
                    run(&net, &q)[1][0],
                    JourneyCell::Found { walking_s: 52, .. }
                ),
                exact && inside
            );
        }
    }
}

#[test]
fn walking_budget_includes_the_last_second_of_access_and_egress() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    for (access, egress, seconds) in [
        (-77.04932, -77.03068, 59),
        (-77.04931, -77.03069, 60),
        (-77.04930, -77.03070, 61),
    ] {
        for turns in [false, true] {
            for at_origin in [false, true] {
                let mut q = query();
                q.policy.walk_intersections = turns;
                q.origins = vec![viafold::Coordinate::new(
                    if at_origin { access } else { -77.05 },
                    38.9,
                )];
                q.destinations = vec![viafold::Coordinate::new(
                    if at_origin { -77.03 } else { egress },
                    38.91,
                )];
                for arrive_by in [false, true] {
                    q.arrive_by = arrive_by;
                    q.at_s = vec![if arrive_by { 30700 } else { 28500 }];
                    q.limits.walk_minutes = 2;
                    let reference = run(&net, &q)[0][0];
                    // The connector at the other end takes one second.
                    assert!(
                        matches!(reference, JourneyCell::Found { walking_s, .. } if walking_s == seconds + 1)
                    );
                    q.limits.walk_minutes = 1;
                    verify(&net, &q);
                    let expected = if seconds <= 60 {
                        reference
                    } else {
                        JourneyCell::Unreachable
                    };
                    assert_eq!(
                        run(&net, &q)[0][0],
                        expected,
                        "{seconds}s, turns={turns}, access={at_origin}, arrive_by={arrive_by}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_served_stop_beyond_the_first_two_hundred_remains_reachable() {
    let net = network(include_bytes!("fixtures/crowded.zip"));
    let mut q = query();
    q.origins = vec![viafold::Coordinate::new(-77.05, 38.901)];
    q.destinations = vec![viafold::Coordinate::new(-77.03, 38.909)];
    for turns in [false, true] {
        q.policy.walk_intersections = turns;
        for arrive_by in [false, true] {
            q.arrive_by = arrive_by;
            q.at_s = vec![if arrive_by { 30900 } else { 28500 }];
            verify(&net, &q);
            assert!(matches!(
                run(&net, &q)[0][0],
                JourneyCell::Found { boardings: 2, .. }
            ));
        }
    }
}

#[test]
fn same_clocks_at_boarding_and_arrival_boundaries() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    let rows = run(&net, &q);
    assert_eq!(
        rows[0][1],
        JourneyCell::Found {
            departure_s: 28500,
            arrival_s: 30601,
            duration_s: 2101,
            walking_s: 2,
            boardings: 2,
            estimated: false
        }
    );
    assert_eq!(rows[2][1], JourneyCell::Unreachable);
    assert_eq!(rows[0], rows[3]);
    verify(&net, &q);
    q.at_s = vec![30600, 30601, 30602, 30601];
    q.arrive_by = true;
    let full = run(&net, &q);
    assert_eq!(full[0][1], JourneyCell::Unreachable);
    assert_eq!(
        full[1][1],
        JourneyCell::Found {
            departure_s: 28738,
            arrival_s: 30601,
            duration_s: 1863,
            walking_s: 2,
            boardings: 2,
            estimated: false
        }
    );
    verify(&net, &q);
    q.cell_budget = q.destinations.len() * q.at_s.len();
    q.limits.threads = 1;
    assert_eq!(full, run(&net, &q));
    q.policy.walk_intersections = true;
    q.policy.board_slack_s = 0;
    q.policy.transfer_slack_s = 120;
    q.limits.max_snap_m = Some(5.);
    verify(&net, &q);
}

#[test]
fn estimates_access_rules_and_through_trips_follow_the_same_policy() {
    for feed in [
        include_bytes!("fixtures/headways.zip").as_slice(),
        include_bytes!("fixtures/split.zip"),
        include_bytes!("fixtures/station_closed.zip"),
        include_bytes!("fixtures/pathways.zip"),
        include_bytes!("fixtures/evidence.zip"),
        include_bytes!("fixtures/dense.zip"),
    ] {
        let net = network(feed);
        for allow in [true, false] {
            let mut q = query();
            q.allow_estimates = allow;
            verify(&net, &q);
            q.at_s = vec![30600, 30601, 31201];
            q.arrive_by = true;
            verify(&net, &q);
        }
    }
}

#[test]
fn across_service_dates_and_with_static_street_modes() {
    let net = network(include_bytes!("fixtures/through_night.zip"));
    let mut q = query();
    q.date = 20260717;
    q.at_s = vec![85800, 86100, 86400, 86460];
    q.limits.adjacent_days = true;
    verify(&net, &q);
    q.at_s = vec![87599, 87600, 87601, 89999];
    q.arrive_by = true;
    verify(&net, &q);
    q.limits.adjacent_days = false;
    q.limits.walk_minutes = 40;
    q.policy.direct_walk_s = Some(2300);
    for mode in [TravelMode::Walk, TravelMode::Drive, TravelMode::Bike] {
        q.mode = mode;

        for arrive_by in [false, true] {
            q.arrive_by = arrive_by;
            q.at_s = if arrive_by {
                vec![3600, 4500, 4800, 86399]
            } else {
                vec![0, 899, 1200, 82799]
            };
            verify(&net, &q);
        }
    }
}

#[test]
fn validate_the_whole_request_before_emitting_any_rows_and_respect_cancellation() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    for change in 0..7 {
        let mut q = query();
        match change {
            0 => q.at_s.push(86400),
            1 => q.destinations.clear(),
            2 => q.cell_budget = 11,
            3 => q.limits.threads = 9,
            4 => q.at_s = vec![30000; 65],
            5 => q.at_s.clear(),
            _ => q.origins.push(viafold::Coordinate::new(0., 91.)),
        }
        assert!(
            net.journey_matrix(&q, |_| panic!("partial output"))
                .is_err()
        );
        assert!(
            net.journey_durations(&q, |_| panic!("partial output"))
                .is_err()
        );
    }
    let mut seen = 0;
    let stopped = net.journey_matrix(&query(), |_| {
        seen += 1;
        Err("reader gone".into())
    });
    assert_eq!(seen, 1);
    assert_eq!(stopped.unwrap_err(), "reader gone");
    for already_cancelled in [false, true] {
        let token = k::CancelToken::new();
        if already_cancelled {
            token.cancel();
        }
        let mut count = 0;
        let error = net
            .journey_matrix_with_cancel(&query(), &token, |_| {
                token.cancel();
                count += 1;
                Ok(())
            })
            .unwrap_err();
        assert!(error.contains("cancelled"));
        assert_eq!(count, usize::from(!already_cancelled));
    }
    assert_eq!(run(&net, &query()).len(), 8);
}

#[test]
fn kernel_rejects_malformed_pairs_inconsistent_windows_and_unavailable_fares() {
    use k::{JourneyWindow, TripOptionsParams, journey_times};
    let graph = network(include_bytes!("fixtures/fixture.zip"));
    let one = [(38.9, -77.05)];
    let default = TripOptionsParams::default();
    let run = |to: &[(f64, f64)], clocks: &[JourneyWindow], options: &TripOptionsParams| {
        journey_times(graph.network(), &one, to, clocks, options)
    };
    let clock = JourneyWindow {
        start_s: 28500,
        deadline_s: 32100,
        arrive_by: false,
    };
    assert!(run(&[], &[clock], &default).is_err());
    assert!(run(&one, &[], &default).is_err());
    for (start_s, deadline_s) in [(-1, 5), (100, 99), (0, 172800), (0, 172799)] {
        assert!(
            run(
                &one,
                &[JourneyWindow {
                    start_s,
                    deadline_s,
                    ..clock
                }],
                &default
            )
            .is_err()
        );
    }
    let mut fare = default;
    fare.max_fare = 1.5;
    assert!(
        run(&one, &[clock], &fare)
            .unwrap_err()
            .to_string()
            .contains("fare")
    );
}

#[test]
fn predictions_do_not_displace_published_times_in_a_strict_batch() {
    let graph = network(include_bytes!("fixtures/fixture.zip"));
    let changed = k::apply_trip_updates(
        graph.network(),
        "line",
        20260715,
        &[k::TripUpdate {
            trip: "T2".into(),
            delay_s: Some(60),
            ..Default::default()
        }],
    )
    .unwrap();
    let updated = Engine::new(changed).unwrap();
    let mut q = query();
    let strict = run(&updated, &q);
    assert!(matches!(
        strict[0][0],
        JourneyCell::Found {
            estimated: false,
            ..
        }
    ));
    assert_eq!(strict[0][1], JourneyCell::EstimatesRequired);
    assert_eq!(strict[2][1], JourneyCell::Unreachable);
    verify(&updated, &q);
    q.allow_estimates = true;
    let permissive = run(&updated, &q);
    assert!(matches!(
        permissive[0][1],
        JourneyCell::Found {
            estimated: true,
            arrival_s: 30661,
            ..
        }
    ));
    verify(&updated, &q);
}

#[test]
fn bounds_follow_the_destination_and_endpoint_clocks_are_scoped_to_the_request() {
    let graph = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    q.limits.threads = 1;
    q.origins = vec![q.origins[0], q.origins[1], q.origins[0]];
    q.destinations = vec![
        q.destinations[1],
        q.destinations[0],
        q.destinations[1],
        q.origins[0],
    ];
    let initial = run(&graph, &q);
    verify(&graph, &q);
    let mut alternate = q.clone();
    alternate.allow_estimates = true;
    alternate.arrive_by = true;
    alternate.at_s = vec![30600, 30601, 31000];
    alternate.policy.walk_intersections = true;
    alternate.limits.walk_kmh = 4.5;
    alternate.limits.threads = 3;
    alternate.policy.board_slack_s = 0;
    alternate.limits.walk_minutes = 20;
    let other = run(&graph, &alternate);
    verify(&graph, &alternate);
    std::thread::scope(|s| {
        let a = s.spawn(|| run(&graph, &alternate));
        let b = s.spawn(|| run(&graph, &q));
        assert_eq!(other, a.join().unwrap());
        assert_eq!(initial, b.join().unwrap());
    });
    q.cell_budget = q.at_s.len() * q.destinations.len();
    assert_eq!(run(&graph, &q), initial);
}

#[test]
fn direct_clocks_match_street_only_with_and_without_access_coverage() {
    // The fixture only runs buses. Selecting rail retains the transit
    // searches and their access extents, while only a direct walk can win.
    use viafold::Coordinate;
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    q.at_s = vec![28_500];
    q.limits.threads = 1;
    q.origins
        .extend([Coordinate::new(-77.04965, 38.9), q.origins[0]]);
    q.destinations.extend([
        Coordinate::new(-77.04955, 38.9),
        Coordinate::new(-77.05, 38.901),
        Coordinate::new(-77.045, 38.9025),
        q.origins[0],
        q.destinations[0],
    ]);
    for (minutes, direct) in [
        (1, None),
        (3, Some(0)),
        (2, Some(112)),
        (1, Some(1_800)),
        (20, None),
    ] {
        q.limits.walk_minutes = minutes;
        q.policy.direct_walk_s = direct;
        for turns in [false, true] {
            q.policy.walk_intersections = turns;
            for reverse in [false, true] {
                q.arrive_by = reverse;
                q.mode = TravelMode::Walk;
                q.limits.transit_modes = None;
                let expected = run(&net, &q);
                q.mode = TravelMode::Transit;
                q.limits.transit_modes = Some(vec!["RAIL".into()]);
                assert_eq!(
                    run(&net, &q),
                    expected,
                    "{minutes} {direct:?} {turns} {reverse}"
                );
            }
        }
    }
}

#[test]
fn many_direct_walks_match_point_routes_beyond_the_exit_cache_limit() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    q.origins.truncate(1);
    q.at_s.truncate(1);
    q.destinations = (0..1030)
        .map(|i| {
            viafold::Coordinate::new(
                -77.05 + f64::from(i % 39) * 0.00012,
                38.9 + f64::from(i / 39) * 0.00009,
            )
        })
        .collect();
    q.limits.threads = 1;
    q.limits.transit_modes = Some(vec!["RAIL".into()]);
    let reference = |q: &JourneyMatrixRequest| {
        let mut single = q.clone();
        single.mode = TravelMode::Walk;
        single.limits.transit_modes = None;
        run(&net, &single)
    };
    assert_eq!(run(&net, &q), reference(&q));
    q.destinations.reverse();
    q.policy.direct_walk_s = Some(112);
    q.limits.walk_kmh = 4.5;
    q.origins[0] = viafold::Coordinate::new(-77.04965, 38.9005);
    assert_eq!(run(&net, &q), reference(&q));
}

#[test]
fn shared_departures_replay_only_the_transfers_that_need_a_real_walk() {
    let streets = [
        (
            &include_bytes!("fixtures/barriers.osm.pbf")[..],
            &include_bytes!("fixtures/stair_transfer.zip")[..],
        ),
        (
            include_bytes!("fixtures/grid.osm.pbf"),
            include_bytes!("fixtures/pathways.zip"),
        ),
        (
            include_bytes!("fixtures/grid.osm.pbf"),
            include_bytes!("fixtures/station_fractional.zip"),
        ),
    ];
    for (street, feed) in streets {
        let graph =
            k::build_from_bytes(street, &[("service", feed)], &BuildOptions::default()).unwrap();
        let net = Engine::new(k::Network::from_bytes(&graph.to_bytes()).unwrap()).unwrap();
        let mut q = query();
        q.destinations
            .extend([q.origins[0], viafold::Coordinate::new(-77.0497, 38.9003)]);
        q.at_s = vec![28_500, 28_738, 28_500];
        q.limits.threads = 1;
        for turns in [false, true] {
            q.policy.walk_intersections = turns;
            for (factor, minutes) in [(1., 8), (2., 8), (2., 5)] {
                q.limits.walk_minutes = minutes;
                q.policy.stairs_time_factor = factor;
                verify(&net, &q);
            }
        }
    }
}

#[test]
fn shared_deadline_rows_keep_origin_walks_windows_and_evidence_independent() {
    for feed in [
        include_bytes!("fixtures/fixture.zip").as_slice(),
        include_bytes!("fixtures/evidence.zip"),
        include_bytes!("fixtures/through.zip"),
        include_bytes!("fixtures/dense.zip"),
    ] {
        let graph = network(feed);
        for allow_estimates in [false, true] {
            let mut q = query();
            q.limits.threads = 1;
            q.arrive_by = true;
            q.allow_estimates = allow_estimates;
            q.at_s = vec![30600, 30599, 30601, 31201, 30600];
            let [a, b] = [q.origins[0], q.origins[1]];
            let c = q.destinations[1];
            q.origins = vec![a, b, a, c, b, a];
            q.destinations = vec![c, b, c];
            verify(&graph, &q);
            let shared = run(&graph, &q);
            q.cell_budget = q.at_s.len() * q.destinations.len();
            assert_eq!(shared, run(&graph, &q));
            q.cell_budget *= q.origins.len();
            q.limits.threads = 3;
            assert_eq!(shared, run(&graph, &q));
        }
    }
}

#[test]
fn dense_street_legs_match_individual_walks_at_projection_and_turn_boundaries() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    let a = q.origins[0];
    let b = q.origins[1];
    let c = viafold::Coordinate::new(-77.04965, 38.9005);
    let d = viafold::Coordinate::new(-77.04845, 38.90009);
    q.origins = vec![a, b, d, c, a];
    q.destinations = vec![d, a, b, c, d];
    q.at_s = vec![28_500, 30_601];
    for arrive_by in [false, true] {
        q.arrive_by = arrive_by;
        for turns in [false, true] {
            q.policy.walk_intersections = turns;
            for limit in [0, 111, 112, 113, 300, 301] {
                q.policy.direct_walk_s = Some(limit);
                q.cell_budget = q.origins.len() * q.destinations.len() * q.at_s.len();
                q.limits.threads = 3;
                let shared = run(&net, &q);
                verify(&net, &q);
                q.cell_budget = q.destinations.len() * q.at_s.len();
                q.limits.threads = 1;
                assert_eq!(shared, run(&net, &q));
            }
        }
    }
}

#[test]
fn full_strict_batch_falls_back_without_losing_a_clock_or_changing_a_status() {
    let net = network(include_bytes!("fixtures/evidence.zip"));
    let mut q = query();
    q.allow_estimates = false;
    q.limits.threads = 1;
    q.arrive_by = true;
    q.at_s = (30_569..30_633).collect();
    q.destinations = vec![q.destinations[1]];
    q.origins.push(q.origins[0]);
    // A strict miss can require two reverse rows per clock. Exercise
    // both sides of the last available row and then revisit the column.
    verify(&net, &q);
    let all = run(&net, &q);
    q.at_s.reverse();
    let reversed = run(&net, &q);
    for (a, b) in all.chunks(q.at_s.len()).zip(reversed.chunks(q.at_s.len())) {
        assert!(a.iter().eq(b.iter().rev()));
    }
}

#[test]
fn transfer_minimum_applies_to_timed_rows_and_deadlines() {
    let net = network(include_bytes!("fixtures/specific_change.zip"));
    let mut q = query();
    for after_minimum in [false, true] {
        let mode = if after_minimum {
            "after_minimum"
        } else {
            "after_walk"
        };
        q.policy = serde_json::from_value(
            serde_json::json!({"transfer_slack_mode":mode,"transfer_slack_s":1}),
        )
        .unwrap();
        for reverse in [false, true] {
            q.arrive_by = reverse;
            q.at_s = if reverse {
                vec![30601, 30600, 30601]
            } else {
                vec![28500, 28738, 28500]
            };
            let rows = run(&net, &q);
            assert_eq!(
                matches!(
                    rows[0][1],
                    JourneyCell::Found {
                        arrival_s: 30601,
                        ..
                    }
                ),
                !after_minimum
            );
            verify(&net, &q);
        }
    }
}

#[test]
fn fractional_station_walks_survive_cache_switches_and_worker_boundaries() {
    use viafold::PathwayTiming::{Otp, PerStep, WalkSpeed};
    let net = network(include_bytes!("fixtures/station_clock.zip"));
    let mut q = query();
    for (timing, speed, arrival) in [
        (PerStep, 3.6, Some(31208)),
        (Otp, 3.6, Some(30608)),
        (WalkSpeed, 1.8, None),
        (WalkSpeed, 3.6, Some(30608)),
        (PerStep, 3.6, Some(31208)),
        (Otp, 7.2, Some(30608)),
    ] {
        q.policy.pathway_timing = timing;
        q.limits.walk_kmh = speed;
        for reverse in [false, true] {
            q.arrive_by = reverse;
            q.at_s = if reverse {
                vec![30608, 30607, 31208, 30608]
            } else {
                vec![28500, 28721, 28722, 28500]
            };
            q.limits.threads = 2;
            let rows = run(&net, &q);
            let first = match rows[0][1] {
                JourneyCell::Found { arrival_s, .. } => Some(arrival_s),
                _ => None,
            };
            assert_eq!(first, arrival.filter(|&s| !reverse || s <= 30608));
            verify(&net, &q);
            q.limits.threads = 1;
            assert_eq!(rows, run(&net, &q));
        }
    }
}

#[test]
fn mixed_margins_and_headway_clocks_agree_at_the_last_second() {
    use viafold::FrequencyWait::{FullHeadway, HalfHeadway};
    let mut q = query();
    q.arrive_by = true;
    q.at_s = vec![30599, 30600, 30601, 30600];
    let [a, x] = [q.origins[0], q.origins[1]];
    let b = q.destinations[1];
    q.origins = vec![a, x, b, x, a];
    q.destinations = vec![x, b, b];
    for service in [
        include_bytes!("fixtures/headways.zip").as_slice(),
        include_bytes!("fixtures/dense.zip"),
        include_bytes!("fixtures/frequency_dwell.zip"),
    ] {
        let graph = network(service);
        for wait in [HalfHeadway, FullHeadway] {
            for (board, change) in [(0, 61), (61, 0), (1, 120)] {
                q.policy.frequency_wait = wait;
                q.policy.board_slack_s = board;
                q.policy.transfer_slack_s = change;
                q.cell_budget = q.origins.len() * q.destinations.len() * q.at_s.len();
                q.limits.threads = 1;
                verify(&graph, &q);
                let shared = run(&graph, &q);
                assert!(
                    shared
                        .iter()
                        .flatten()
                        .any(|c| matches!(c, JourneyCell::Found { boardings: 1.., .. }))
                );
                q.limits.threads = 3;
                q.cell_budget = q.destinations.len() * q.at_s.len();
                assert_eq!(shared, run(&graph, &q));
            }
        }
    }
}

#[test]
fn compact_rows_keep_zero_estimates_and_missing_values_separate() {
    use JourneyDuration::*;
    use serde_json::json;
    use viafold::DurationRow;
    let row = DurationRow {
        origin: 2,
        sample: 1,
        at_s: 61,
        arrive_by: true,
        cells: &[
            Found {
                duration_s: 0,
                estimated: false,
            },
            Unreachable,
            EstimatesRequired,
            Found {
                duration_s: 1,
                estimated: true,
            },
            EstimatesRequired,
            Found {
                duration_s: 1,
                estimated: true,
            },
        ],
    };
    assert_eq!(
        serde_json::to_value(row).unwrap(),
        json!({
            "origin":2, "sample":1, "at_s":61, "arrive_by":true,
            "duration_s":[0,null,null,1,null,1], "estimated":[3,5], "estimates_required":[2,4]
        })
    );
    assert!(std::mem::size_of::<JourneyDuration>() <= 8);
}

#[test]
fn compact_rows_discard_unused_deadline_slack_and_stop_on_errors() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    q.arrive_by = true;
    q.at_s = vec![30600, 30601, 30659, 30659];
    q.cell_budget = q.at_s.len() * q.destinations.len();
    let mut seen = 0;
    net.journey_durations(&q, |r| {
        if r.origin == 0 {
            assert_eq!(
                r.cells[1],
                if r.sample == 0 {
                    JourneyDuration::Unreachable
                } else {
                    JourneyDuration::Found {
                        duration_s: 1863,
                        estimated: false,
                    }
                }
            );
        }
        seen += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, 8);
    let stopped = net.journey_durations(&q, |_| Err("reader gone".into()));
    assert_eq!(stopped.unwrap_err(), "reader gone");
    for cancel_at in [0, 1, 4, 8] {
        let token = k::CancelToken::new();
        if cancel_at == 0 {
            token.cancel();
        }
        let mut count = 0;
        let error = net
            .journey_durations_with_cancel(&q, &token, |_| {
                count += 1;
                if count == cancel_at {
                    token.cancel();
                }
                Ok(())
            })
            .unwrap_err();
        assert!(error.contains("cancelled"));
        assert_eq!(count, cancel_at);
    }
    verify(&net, &q);
}

#[test]
fn reusable_rows_clear_misses_inside_and_between_chunks() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = query();
    let a = q.origins[0];
    let b = q.origins[1];
    let off = q.destinations[2];
    let last = q.destinations[1];
    q.destinations = vec![off, last, off, b, last];
    q.origins = vec![a, off, b, off, off, off, a, b];
    for arrive_by in [false, true] {
        q.arrive_by = arrive_by;
        q.at_s = if arrive_by {
            vec![30600, 30601, 30600]
        } else {
            vec![28500, 28739, 28500]
        };
        for size in [1, 3, 8] {
            q.cell_budget = size * q.destinations.len() * q.at_s.len();
            verify(&net, &q);
        }
    }
    q.destinations.fill(off);
    verify(&net, &q);
}

#[test]
fn repeated_entrances_never_merge_with_nearby_points_or_bypass_raw_limits() {
    use viafold::Coordinate;
    let net = network(include_bytes!("fixtures/station_entrances.zip"));
    let from = Coordinate::new(-77.04960031, 38.90012073);
    let to = Coordinate::new(-77.03050031, 38.90987133);
    let neighbour = |p: Coordinate| Coordinate::new(p.longitude().next_up(), p.latitude());
    let mut q = query();
    q.policy.exact_entrances = true;
    q.origins = vec![from, neighbour(from), from];
    q.destinations = vec![to, neighbour(to), to];
    for arrive_by in [false, true] {
        q.arrive_by = arrive_by;
        q.at_s = if arrive_by {
            vec![30607, 30606, 30607]
        } else {
            vec![28724, 28725, 28724]
        };
        q.cell_budget = 27;
        verify(&net, &q);
        let rows = run(&net, &q);
        assert!(matches!(
            rows[0][0],
            JourneyCell::Found { walking_s: 52, .. }
        ));
        assert_eq!(rows[0], rows[2]);
        assert_eq!(rows[0], rows[6]);
        assert_eq!(rows[0][0], rows[0][2]);
        assert_ne!(rows[0][0], rows[3][0]);
        assert_ne!(rows[0][0], rows[0][1]);
        q.cell_budget = 9;
        assert_eq!(run(&net, &q), rows);
        q.cell_budget = 8;
        assert!(
            net.journey_durations(&q, |_| panic!("invalid budget"))
                .is_err()
        );
    }
    q.at_s = vec![30607; 64];
    q.origins = vec![from; 33];
    q.destinations = vec![to; 32];
    q.cell_budget = 65536;
    assert!(
        net.journey_matrix(&q, |_| panic!("too many raw cells"))
            .is_err()
    );
}

/// A latest feasible suffix proves the starting time, but the passenger
/// can reach the same interchange early enough for a faster onward trip.
/// The example uses an actual directed station walk and a published minimum.
#[test]
fn latest_departure_keeps_the_earliest_qualifying_onward_vehicle() {
    use viafold::{PathwayTiming, TransferSlackMode};
    let net = network(include_bytes!("fixtures/station_change.zip"));
    let mut q = query();
    q.origins.truncate(1);
    q.destinations = vec![q.destinations[1]];
    q.policy.board_slack_s = 0;
    q.policy.transfer_slack_mode = TransferSlackMode::AfterMinimum;
    q.policy.pathway_timing = PathwayTiming::Otp;
    q.policy.exact_entrances = true;
    q.limits.walk_kmh = 3.6;
    let latest = 28_800 - 15;
    let change_arrival = 29_400;
    let onward = [(29_700, 30_600), (30_300, 31_200)];
    for margin in [59, 60, 61] {
        q.policy.transfer_slack_s = margin;
        // Walk 30 s. The published 240 s already includes that interval.
        let ready = change_arrival + 240 + u32::from(margin);
        let qualifies = |(board, arrive): &(u32, u32)| *board >= ready && *arrive + 7 <= 31_207;
        let latest_suffix = onward.iter().copied().rfind(qualifies).unwrap().1 + 7;
        let earliest = onward.iter().copied().find(qualifies).unwrap().1 + 7;
        assert_eq!(latest_suffix - earliest, if margin <= 60 { 600 } else { 0 });
        q.arrive_by = true;
        q.at_s = vec![earliest - 1, earliest, earliest + 1, 31_207];
        let rows = run(&net, &q);
        assert_eq!(rows[0][0], JourneyCell::Unreachable);
        for row in &rows[1..] {
            assert_eq!(
                row[0],
                JourneyCell::Found {
                    departure_s: latest,
                    arrival_s: earliest,
                    duration_s: earliest - latest,
                    walking_s: 52,
                    boardings: 2,
                    estimated: false
                }
            );
        }
        verify(&net, &q);
        q.arrive_by = false;
        q.at_s = vec![latest - 1, latest, latest + 1];
        let forward = run(&net, &q);
        assert_eq!(forward[1][0], rows[3][0]);
        assert_eq!(forward[2][0], JourneyCell::Unreachable);
        verify(&net, &q);
    }
}
