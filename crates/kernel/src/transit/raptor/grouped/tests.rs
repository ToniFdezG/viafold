use super::*;

#[test]
fn every_stop_and_every_draw_matches_the_entry_by_entry_scan() {
    compare(include_bytes!("../../../../../../tests/fixtures/dense.zip"));
}

#[test]
fn short_patterns_with_a_single_active_template_match_individual_vehicles() {
    compare(include_bytes!(
        "../../../../../../tests/fixtures/headways.zip"
    ));
}

#[test]
fn loops_crossing_templates_and_restricted_stops_match_individual_vehicles() {
    compare(include_bytes!(
        "../../../../../../tests/fixtures/loop_frequencies.zip"
    ));
}

fn compare(feed: &[u8]) {
    use super::super::{route_stop_major, Filtered, RaptorRequest, StopTimes, TransitMode};
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[("city.zip", feed)],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let (layer, data) = graph.transit_parts().unwrap();
    let active = vec![true; layer.services.len()];
    let dense: Vec<_> = (0..layer.stop_ids.len())
        .map(|i| (i as u32, (i as i32 * 47 + 101) % 300))
        .collect();
    let last = (dense.len() - 1) as u32;
    for start in [
        27779, 27839, 27840, 27841, 28200, 28739, 28800, 28861, 29639, 29640, 29760, 30200,
    ] {
        let make = || {
            let allowed = layer
                .allowed_patterns(&active, TransitMode::ALL, None)
                .unwrap();
            let mut filtered =
                Filtered::new(layer, &active, &allowed, &crate::CancelToken::default()).unwrap();
            filtered
                .restrict_window(layer, start, 4, 3600, &crate::CancelToken::default())
                .unwrap();
            filtered
        };
        let mut optimized = make();
        // Reusing a filter for an empty late window must leave every
        // original trip available again on a return to the morning.
        optimized
            .restrict_window(layer, 100000, 1, 1200, &crate::CancelToken::default())
            .unwrap();
        assert!(optimized.groups.iter().all(Vec::is_empty));
        optimized
            .restrict_window(layer, start, 4, 3600, &crate::CancelToken::default())
            .unwrap();
        assert!(optimized.groups.iter().any(|g| !g.is_empty()));
        let mut reference = make();
        reference.groups.clear();
        for seed in [0, 1, 7, 1729, 10101] {
            let req = RaptorRequest {
                from_time: start,
                time_window: 4,
                max_rides: 3,
                max_duration: 3600,
                walk_mms: 1000,
                max_walk_min: 5,
                monte_carlo_draws: 20,
                seed: Some(seed),
                origin: (38.9, -77.05),
            };
            for access in [
                &[(0u32, 1)][..],
                &[(0, 100), (1, 31), (last, 255)],
                &[(2, 77)],
                &dense,
            ] {
                let query = |filtered: &Filtered| {
                    let mut out = StopTimes::default();
                    route_stop_major(
                        layer,
                        &data.transfers,
                        filtered,
                        access,
                        &req,
                        &crate::CancelToken::new(),
                        &mut out,
                    );
                    (out.data, out.min)
                };
                assert_eq!(
                    query(&optimized),
                    query(&reference),
                    "start {start}, seed {seed}"
                );
            }
        }
    }
}

#[test]
fn first_vehicle_boundary_preserves_the_reference_one_second_exception() {
    for h in [1, 2, 7, 60, 130] {
        for span in [0, 1, 7, 59, 180] {
            let p = Period {
                start: 100,
                end: 100 + span,
                headway: h,
            };
            for offset in 0..h {
                for ready in 0..400 {
                    let first = p.start + offset;
                    let n = (p.end - first) / h + 1;
                    let k = if ready - 1 <= first {
                        0
                    } else {
                        (ready - 1 - first) / h + 1
                    };
                    let expected = if k < n { first + k * h } else { i32::MAX };
                    assert_eq!(p.next(ready, offset), expected);
                }
            }
        }
    }
}

#[test]
fn a_zero_duration_ride_can_arrive_just_inside_the_time_limit() {
    // All times are whole seconds. A zero-duration pair of calls can be
    // different platforms whose timetable omits sub-minute travel time.
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "city.zip",
            include_bytes!("../../../../../../tests/fixtures/headways.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let (layer, _) = graph.transit_parts().unwrap();
    let mut pattern = layer
        .patterns
        .iter()
        .find(|p| p.has_frequencies)
        .unwrap()
        .clone();
    let mut trip = pattern
        .trips
        .iter()
        .find(|t| t.is_frequency())
        .unwrap()
        .clone();
    trip.times.stored_mut().fill(0);
    trip.frequencies.truncate(1);
    let entry = &mut trip.frequencies[0];
    entry.start = 100;
    entry.end = 101;
    entry.headway = 20;
    pattern.trips = vec![trip].into();
    let groups = group(&pattern, [0].into_iter(), &[0]);
    assert_eq!(groups.len(), 1);
    let mut offsets = Offsets::new(layer, crate::jcompat::MersenneTwister::from_long(1));
    offsets.offsets.push(19);
    let n = layer.stop_ids.len();
    let from = pattern.stops[0] as usize;
    let to = pattern.stops[1] as usize;
    for (ready, end, expected) in [
        (119, 119, i32::MAX),
        (120, 120, 119),
        (121, 120, i32::MAX),
        (121, 122, i32::MAX),
    ] {
        let mut states = [
            State::<false>::new(n, end, 0),
            State::<false>::new(n, end, 0),
        ];
        states[0].best[from] = ready - MINIMUM_BOARD_WAIT_SEC;
        Scan::default().run(
            &groups,
            &pattern,
            &mut states,
            1,
            FreqMode::MonteCarlo,
            &offsets,
        );
        assert_eq!(states[1].best_nt[to], expected);
    }
    // Revert to the ordinary scan if a slot or the clock range cannot be represented.
    #[cfg(target_pointer_width = "64")]
    assert!(group(&pattern, [0].into_iter(), &[1 + u32::MAX as usize]).is_empty());
    pattern.trips[0].times.set(0, -1, 0);
    assert!(group(&pattern, [0].into_iter(), &[0]).is_empty());
}
