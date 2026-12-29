//! Independent counts and hand-computed strategy costs for pooled service.
use viafold::kernel::{self as k, FrequencyDemand, Network, TransitMode, TripOptionsParams};

type Point = (f64, f64);
const A: Point = (38.900, -77.050);
const H: Point = (38.905, -77.040);
const B: Point = (38.910, -77.030);
const GRID: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const FEED: &[u8] = include_bytes!("fixtures/frequency_assignment.zip");
const CHANGE: &[u8] = include_bytes!("fixtures/frequency_change.zip");

fn network(feed: &[u8]) -> Network {
    k::build_from_bytes(GRID, &[("test.zip", feed)], &Default::default()).unwrap()
}

fn params() -> TripOptionsParams {
    let mut p = TripOptionsParams::default();
    p.date = 20260715;
    p.transit_modes = vec![TransitMode::Bus, TransitMode::Rail];
    p.max_walk_time = 3;
    p.max_trip_duration = 60;
    p.max_rides = 2;
    p.timing.board_slack_s = 0;
    p.timing.transfer_slack_s = 0;
    p
}

fn demand(origin: Point, destination: Point, passengers: f64) -> FrequencyDemand {
    FrequencyDemand {
        origin,
        destination,
        start_s: 28800,
        passengers,
    }
}

fn close(got: f64, expected: f64) {
    assert!((got - expected).abs() < 1e-8, "{got} != {expected}");
}

#[test]
fn first_suitable_line_splits_passengers_and_preserves_intermediate_dwell() {
    let net = network(FEED);
    let mut p = params();
    let input = [
        demand(A, B, 7.5),
        demand(B, A, 3.),
        demand(A, B, 4.5),
        demand(H, B, 3.),
        demand(A, A, 0.25),
    ];
    let run = |p: &TripOptionsParams| k::frequency_assignment(&net, &input, 1800, p).unwrap();
    let result = run(&p);
    let [Some(a), None, Some(same), Some(h), Some(zero)] = result.pairs[..] else {
        panic!("{result:?}");
    };
    assert_eq!(a, same);
    close(zero.total_s(), 0.);
    close(zero.boardings, 0.);
    // The first two lines have 3 and 6 departures. The third offers
    // 18 but its ride alone takes 900 s, longer than 640 + 100 s.
    close(a.riding_s, (600. + 2. * 660.) / 3. + 900.);
    close(a.waiting_s, 900. / 9. + 900. / 2.);
    close(a.boardings, 2.);
    close(h.riding_s, 900.);
    close(h.waiting_s, 450.);
    close(h.boardings, 1.);
    let loads = |first, seconds| {
        result
            .rides
            .iter()
            .filter(|r| r.first == first && r.riding_s == seconds)
            .map(|r| r.passengers)
            .sum::<f64>()
    };
    close(loads(true, 600.), 4.);
    close(loads(true, 660.), 8.);
    close(loads(true, 900.), 3.);
    close(loads(false, 900.), 12.);
    close(result.rides.iter().map(|r| r.passengers).sum(), 27.);
    close(
        result.rides.iter().map(|r| r.riding_s * r.passengers).sum(),
        a.riding_s * 12. + h.riding_s * 3.,
    );
    p.timing.full_headway = true;
    p.timing.board_slack_s = 5;
    p.timing.transfer_slack_s = 7;
    let full = run(&p).pairs[0].unwrap();
    close(full.waiting_s, 2. * a.waiting_s + 12.);
    close(full.riding_s, a.riding_s);
    p.max_rides = 1;
    let one = run(&p);
    assert_eq!(one.pairs[0], None);
    close(one.pairs[3].unwrap().waiting_s, 905.);
}

#[test]
fn one_ineligible_onward_trip_changes_the_optimal_inbound_pool() {
    let net = network(CHANGE);
    let input = [demand(A, B, 10.), demand(H, B, 5.)];
    let result = k::frequency_assignment(&net, &input, 1800, &params()).unwrap();
    // Losing the first of two onward departures adds 450s after line M.
    // The 900s slow line ties the fast line with its wait and is redundant.
    let a = result.pairs[0].unwrap();
    close(a.riding_s, 600. + 900.);
    close(a.waiting_s, 300. + 450.);
    close(result.pairs[1].unwrap().waiting_s, 450.);
    assert!(result.rides.iter().all(|r| r.riding_s != 660.));
}

#[test]
fn service_bands_are_half_open_and_use_only_active_runs() {
    for feed in [FEED, CHANGE] {
        let report = viafold::validate_gtfs(feed).unwrap();
        assert_eq!((report.high, report.medium), (0, 0), "{report:?}");
    }
    let net = network(FEED);
    let at = |start_s| FrequencyDemand {
        start_s,
        ..demand(A, H, 3.)
    };
    let mut p = params();
    let input = [at(28800), at(32400), at(28801), at(27900)];
    let run = |p: &TripOptionsParams| k::frequency_assignment(&net, &input, 900, p).unwrap();
    // Exactly three 300 s departures plus 1.5 expected departures.
    // The final sample ends on, and therefore excludes, the first run.
    for date in [20260715, 20260716, 20260718] {
        p.date = date;
        let result = run(&p);
        if date == 20260716 {
            assert!(result.pairs.iter().all(Option::is_none));
            assert!(result.rides.is_empty());
            continue;
        }
        let [Some(a), None, Some(same), None] = result.pairs[..] else {
            panic!("{result:?}");
        };
        assert_eq!(a, same);
        close(a.waiting_s, 100.);
        close(a.riding_s, 640.);
    }
    p.transit_modes = vec![TransitMode::Rail];
    assert!(run(&p).pairs.iter().all(Option::is_none));
}

#[test]
fn transfer_rules_apply_before_the_line_choice() {
    let mut p = params();
    let input = [demand(A, B, 3.)];
    p.timing.transfer_slack_s = 60;
    for (feed, expected) in [
        (include_bytes!("fixtures/weekday.zip").as_slice(), Some(60.)),
        (
            include_bytes!("fixtures/station_closed.zip").as_slice(),
            None,
        ),
        (
            include_bytes!("fixtures/station_minimum.zip").as_slice(),
            Some(301.),
        ),
    ] {
        let net = network(feed);
        for extra in [false, true] {
            p.timing.slack_after_minimum = extra;
            let r = k::frequency_assignment(&net, &input, 1800, &p).unwrap();
            let Some(minimum) = expected else {
                assert!(r.pairs[0].is_none());
                assert!(r.rides.is_empty());
                continue;
            };
            let margin = if extra && minimum > 60. {
                minimum + 60.
            } else {
                minimum
            };
            close(r.pairs[0].unwrap().waiting_s, 450. + 450. + margin);
        }
    }
}

#[test]
fn directed_transfers_replay_the_station_walk_before_loading() {
    let mut p = params();
    p.max_walk_time = 5;
    p.max_trip_duration = 120;
    let input = [demand(A, B, 1.), demand(B, A, 3.)];
    let feed = include_bytes!("fixtures/landing_transfer.zip");
    for (entry, street) in [
        include_bytes!("fixtures/station_forward.osm.pbf").as_slice(),
        include_bytes!("fixtures/station_backward.osm.pbf").as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        let graph =
            k::build_from_bytes(street, &[("test.zip", feed)], &Default::default()).unwrap();
        let net = Network::from_bytes(&graph.to_bytes()).unwrap();
        for timed in [true, false, true] {
            p.timing.walk_intersections = timed;
            let result = k::frequency_assignment(&net, &input, 1800, &p).unwrap();
            let a = result.pairs[entry].unwrap();
            assert!((172.0..=180.).contains(&a.walking_s), "{result:?}");
            close(a.boardings, 2.);
            close(a.waiting_s, 1800.);
            let other = result.pairs[1 - entry];
            assert!(other.is_none(), "{result:?}");
            close(
                result.rides.iter().map(|r| r.passengers).sum(),
                2. * input[entry].passengers,
            );
        }
    }
}

#[test]
fn repeated_stop_positions_and_duplicate_feed_ids_remain_distinct() {
    let mut p = params();
    p.max_rides = 1;
    let loop_feed = include_bytes!("fixtures/loop.zip").as_slice();
    let net = k::build_from_bytes(
        GRID,
        &[("a.zip", loop_feed), ("b.zip", loop_feed)],
        &Default::default(),
    )
    .unwrap();
    let r = k::frequency_assignment(&net, &[demand(A, B, 6.)], 1800, &p).unwrap();
    // Two boarding positions on one loop. The other feed uses the same
    // coordinates and IDs, but these are still distinct waiting platforms.
    let pair = r.pairs[0].unwrap();
    close(pair.riding_s, (690. + 1200.) / 2.);
    close(pair.waiting_s, 450.);
    assert_eq!(r.rides.len(), 2);
    assert_eq!(r.rides[0].pattern, r.rides[1].pattern);
    assert_eq!((r.rides[0].board_pos, r.rides[1].board_pos), (2, 0));
    for line in r.rides {
        close(line.passengers, 3.);
        assert_eq!(line.alight_pos, 3);
    }
    let one = network(loop_feed);
    let r = k::frequency_assignment(&one, &[demand(A, B, 6.)], 1800, &p).unwrap();
    assert_eq!(r.pairs[0], Some(pair));
    let r = k::frequency_assignment(&net, &[demand(A, B, 6.)], 900, &p).unwrap();
    // With a shorter band, the last occurrence alone costs 690 + 450 < 1200.
    close(r.pairs[0].unwrap().riding_s, 690.);
    assert_eq!(r.rides.len(), 1);
    assert_eq!(r.rides[0].board_pos, 2);
}

#[test]
fn no_entry_or_exit_at_an_intermediate_call() {
    let net = network(include_bytes!("fixtures/pass_through.zip"));
    for (from, to, wait) in [(A, B, 900.), (B, A, 150.)] {
        let input = [demand(from, to, 2.), demand(from, H, 3.), demand(H, to, 4.)];
        let r = k::frequency_assignment(&net, &input, 1800, &params()).unwrap();
        let [Some(a), None, None] = r.pairs[..] else {
            panic!("{r:?}")
        };
        close(a.waiting_s, wait);
        close(a.riding_s, 1200.);
        assert_eq!(r.rides.len(), 1);
        assert_eq!((r.rides[0].board_pos, r.rides[0].alight_pos), (0, 2));
    }
}

#[test]
fn invalid_inputs_and_cancellation_never_become_a_missed_route() {
    let net = network(FEED);
    let mut p = params();
    let d = demand(A, B, 1.);
    let invalid = |q: &[FrequencyDemand], w, p: &TripOptionsParams| {
        assert!(matches!(
            k::frequency_assignment(&net, q, w, p),
            Err(k::RouteError::Invalid(_))
        ))
    };
    invalid(&[], 1800, &p);
    invalid(&[d], 0, &p);
    invalid(&[d], 144001, &p);
    for passengers in [0., f64::NAN, f64::INFINITY, -1.] {
        invalid(&[FrequencyDemand { passengers, ..d }], 1800, &p);
    }
    invalid(
        &[FrequencyDemand {
            origin: (90.001, 0.),
            ..d
        }],
        1800,
        &p,
    );
    p.max_rides = 9;
    invalid(&[d], 1800, &p);
    p = params();
    p.arrive_by_s = Some(30600);
    invalid(&[d], 1800, &p);
    p = params();
    p.timing.allow_estimates = false;
    invalid(&[d], 1800, &p);
    p.cancel.cancel();
    assert!(matches!(
        k::frequency_assignment(&net, &[d], 1800, &p),
        Err(k::RouteError::Cancelled)
    ));
}

#[test]
fn one_boarding_can_cover_multiple_lines_even_after_the_band_closes() {
    let net = network(include_bytes!("fixtures/split.zip"));
    let mut p = params();
    p.max_rides = 1;
    let input = [demand(A, B, 2.)];
    let load = |graph: &Network| k::frequency_assignment(graph, &input, 600, &p).unwrap();
    // Only the second bus continues. The first train branches to a
    // third section. Its terminal dwell is part of the second ride.
    for (trip, delay_s, riding, parts) in [
        ("A:2", Some(0), 1680., vec![600., 480., 600.]),
        ("A:2", Some(30), 1650., vec![600., 450., 600.]),
        ("A:2", Some(31), 2249., vec![600., 1649.]),
        ("C:1", None, 2280., vec![600., 1680.]),
        ("A:2", Some(61), 0., vec![]),
    ] {
        let changed = k::apply_trip_updates(
            &net,
            "test",
            p.date,
            &[k::TripUpdate {
                trip: trip.into(),
                delay_s,
                cancelled: delay_s.is_none(),
                ..Default::default()
            }],
        )
        .unwrap();
        let r = load(&changed);
        if parts.is_empty() {
            assert_eq!(r.pairs[0], None);
            assert!(r.rides.is_empty());
            continue;
        }
        let cost = r.pairs[0].unwrap();
        close(cost.riding_s, riding);
        close(cost.waiting_s, 300.);
        close(cost.boardings, 1.);
        let mut charged: Vec<_> = r.rides.iter().map(|r| r.riding_s).collect();
        let mut parts = parts;
        charged.sort_by(f64::total_cmp);
        parts.sort_by(f64::total_cmp);
        assert_eq!(charged, parts);
        assert!(r.rides.iter().all(|r| r.passengers == 2.));
        assert_eq!(r.rides.iter().filter(|r| r.first).count(), 1);
    }
    let reboard = network(include_bytes!("fixtures/reboard.zip"));
    assert_eq!(load(&reboard).pairs[0], None);
}

#[test]
fn through_vehicles_still_have_to_pass_accessibility_checks() {
    use viafold::AccessProfile::{Standard, StepFree, Wheelchair};
    for (profile, ride) in [(Standard, 1680.), (StepFree, 2280.), (Wheelchair, 2280.)] {
        let mut options = k::BuildOptions::default();
        options.profile = profile;
        let net = k::build_from_bytes(
            GRID,
            &[(
                "accessible.zip",
                include_bytes!("fixtures/through_access.zip"),
            )],
            &options,
        )
        .unwrap();
        let mut p = params();
        p.max_rides = 1;
        let input = [demand(A, B, 9.)];
        let r = k::frequency_assignment(&net, &input, 600, &p).unwrap();
        close(r.pairs[0].unwrap().riding_s, ride);
        p.transit_modes = vec![TransitMode::Bus];
        assert_eq!(
            k::frequency_assignment(&net, &input, 600, &p)
                .unwrap()
                .pairs[0],
            None
        );
    }
}

#[test]
fn the_number_of_boardings_is_an_expectation_only_for_the_split() {
    let net = network(include_bytes!("fixtures/through.zip"));
    let input = [demand(A, B, 8.)];
    let r = k::frequency_assignment(&net, &input, 1800, &params()).unwrap();
    // Two equally frequent buses. Four riders change, four remain seated.
    let pair = r.pairs[0].unwrap();
    close(pair.boardings, 1.5);
    close(pair.riding_s, (1500. + 1680.) / 2.);
    close(pair.waiting_s, 450. + 450. / 2.);
    let weight = |test: fn(&k::FrequencyRide) -> bool| {
        r.rides
            .iter()
            .filter(|x| test(x))
            .map(|x| x.passengers)
            .sum::<f64>()
    };
    close(weight(|x| x.first), 8.);
    close(weight(|x| !x.stay_seated), 12.);
    close(weight(|x| x.alights), 12.);
    close(weight(|x| x.stay_seated), 4.);
    close(weight(|x| !x.first && !x.stay_seated), 4.);
}

#[test]
fn expected_trip_budget_is_inclusive_to_the_second() {
    let net = network(FEED);
    let mut p = params();
    p.max_trip_duration = 35;
    for slack in [7, 8, 9] {
        p.timing.board_slack_s = slack;
        let r = k::frequency_assignment(&net, &[demand(A, B, 1.)], 1800, &p).unwrap();
        if slack <= 8 {
            close(r.pairs[0].unwrap().total_s(), 2092. + f64::from(slack));
        } else {
            assert_eq!(r.pairs[0], None);
            assert!(r.rides.is_empty());
        }
    }
}

#[test]
fn the_final_round_keeps_the_first_reachable_pickup_for_every_origin() {
    // M can pick up two groups at different positions. Neither origin
    // can walk to the other, or to the onward line at the interchange.
    let net = network(FEED);
    let mid = (38.902, -77.045);
    let mut group = [
        demand(A, B, 12.),
        demand(mid, B, 9.),
        demand(H, B, 5.),
        demand(B, B, 1.),
    ];
    for rides in [1, 2, 3] {
        let mut p = params();
        p.max_rides = rides;
        let solve =
            |rows: &[FrequencyDemand]| k::frequency_assignment(&net, rows, 1800, &p).unwrap();
        for _ in 0..group.len() {
            let together = solve(&group);
            for (i, r) in group.iter().enumerate() {
                assert_eq!(together.pairs[i], solve(&[*r]).pairs[0]);
                if r.origin == mid {
                    if rides == 1 {
                        assert!(together.pairs[i].is_none());
                    } else {
                        let t = together.pairs[i].unwrap();
                        close(t.riding_s, 330. + 900.);
                        close(t.waiting_s, 150. + 450.);
                    }
                }
            }
            if rides >= 2 {
                let initial = together
                    .rides
                    .iter()
                    .filter(|r| r.first)
                    .map(|r| r.passengers)
                    .sum::<f64>();
                let changes = together
                    .rides
                    .iter()
                    .filter(|r| !r.first && !r.stay_seated)
                    .map(|r| r.passengers)
                    .sum::<f64>();
                close(initial, 26.);
                close(changes, 21.);
            }
            group.rotate_left(1);
        }
    }
}
