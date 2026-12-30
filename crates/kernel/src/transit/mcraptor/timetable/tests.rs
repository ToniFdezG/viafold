use super::*;
use crate::transit::events::EventTimes;

#[test]
fn last_decrease_keeps_both_clocks_across_block_boundaries() {
    let cancel = CancelToken::new();
    let size = RECORDS_PER_CHECK * 3 + 1;
    let mut arrivals = vec![42; size];
    for i in 1..size {
        arrivals[i] = 41;
        assert_eq!(settled_from(&arrivals, &cancel), Ok(i as u32));
        arrivals[i] = 42;
    }
    for clocks in [&[][..], &[0], &arrivals] {
        assert_eq!(settled_from(clocks, &cancel), Ok(0));
    }
    cancel.cancel();
    assert_eq!(settled_from(&arrivals, &cancel), Err(RouteError::Cancelled));
}

#[test]
fn active_trips_keep_service_order_and_repeated_visits_across_blocks() {
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "service.zip",
            include_bytes!("../../../../../../tests/fixtures/fixture.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let (layer, _) = graph.transit_parts().unwrap();
    let mut pattern = layer.patterns[0].clone();
    let trip = pattern.trips[0].clone();
    let stops = RECORDS_PER_CHECK + 1;
    pattern.stops = (0..stops).map(|pos| (pos % 73) as u32).collect();
    pattern.trips = (0..RECORDS_PER_CHECK * 2 + 3)
        .map(|i| {
            let mut t = trip.clone();
            t.service = (i % 2) as u32;
            let mut times = (0..stops)
                .map(|pos| (i * 60 + pos * 10) as i32)
                .collect::<Vec<_>>();
            if i % 3 == 0 {
                times[42] -= 20;
            }
            let mut departures = times.clone();
            if i % 7 == 0 {
                departures[19] += 1;
            }
            t.times = EventTimes::new(times, departures);
            t
        })
        .collect();
    let mut seen = BitSet::new(73);
    let token = CancelToken::new();
    for active in [[true, false], [false, true], [false, false], [true, true]] {
        let table = Timetable::for_pattern(&pattern, &active, &mut seen, &token)
            .unwrap()
            .unwrap();
        let selected = pattern
            .trips
            .iter()
            .filter(|t| active[t.service as usize])
            .collect::<Vec<_>>();
        assert_eq!(table.len(), selected.len());
        for (ti, t) in selected.iter().enumerate() {
            let from = t
                .arrivals()
                .windows(2)
                .rposition(|pair| pair[0] > pair[1])
                .map_or(0, |p| p + 1);
            assert_eq!(table.trips[ti].settled as usize, from);
            for i in 0..stops {
                assert_eq!(table.arrival(&pattern, ti, i), (t.arrivals()[i], i >= from));
                let at = t.departures()[i];
                // At each position departures are strictly increasing in
                // this fixture. A call with dwell must use its departure.
                assert_eq!(table.first_later(&pattern, i, at - 1, 0), Some((ti, at)));
                let next = selected
                    .get(ti + 1)
                    .map(|next| (ti + 1, next.departures()[i]));
                assert_eq!(table.first_later(&pattern, i, at, ti), next);
                assert_eq!(
                    table.first_later(&pattern, i, at + 1, selected.len() - 1),
                    next
                );
            }
        }
        let stopped = CancelToken::new();
        stopped.cancel();
        assert!(matches!(
            Timetable::for_pattern(&pattern, &active, &mut seen, &stopped),
            Err(RouteError::Cancelled)
        ));
        if selected.is_empty() {
            assert!(table.visits.is_empty());
        } else {
            assert_eq!(
                table.visit(73),
                Visit {
                    earlier: true,
                    later: true
                }
            );
            assert_eq!(
                table.visit(0),
                Visit {
                    earlier: false,
                    later: true
                }
            );
            assert_eq!(
                table.visit(stops - 1),
                Visit {
                    earlier: true,
                    later: false
                }
            );
        }
        assert!(seen.ones().next().is_none());
    }
}

#[test]
fn visits_match_each_prefix_and_suffix_with_reused_marks() {
    let cancel = CancelToken::new();
    let mut seen = BitSet::new(130);
    // Include positions on both sides of word boundaries.
    let stops = [0, 63, 64, 129];
    let check = |sequence: &[u32], seen: &mut BitSet| {
        let flags = visits(sequence, seen, &cancel).unwrap();
        let mut repeated = false;
        for (i, stop) in sequence.iter().enumerate() {
            let earlier = sequence[..i].contains(stop);
            let later = sequence[i + 1..].contains(stop);
            repeated |= earlier;
            assert_eq!(
                flags.get(i).copied().unwrap_or_default(),
                Visit { earlier, later },
                "position {i} of {sequence:?}"
            );
        }
        assert_eq!(flags.is_empty(), !repeated);
        assert!(seen.ones().next().is_none());
    };
    for n in 0..=6 {
        for mut key in 0..stops.len().pow(n) {
            let sequence = (0..n)
                .map(|_| {
                    let stop = stops[key % stops.len()];
                    key /= stops.len();
                    stop
                })
                .collect::<Vec<_>>();
            check(&sequence, &mut seen);
        }
    }
    let long = (0..1025).map(|i| (i * 37) % 130).collect::<Vec<_>>();
    check(&long, &mut seen);
    cancel.cancel();
    assert_eq!(
        visits(&long, &mut seen, &cancel),
        Err(RouteError::Cancelled)
    );
    assert!(seen.ones().next().is_none());
}

fn frequency_pattern() -> Pattern {
    let net = crate::build_from_bytes(
        include_bytes!("../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "city.zip",
            include_bytes!("../../../../../../tests/fixtures/headways.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap();
    let (layer, _) = net.transit_parts().unwrap();
    layer.patterns[0].clone()
}

#[test]
fn active_templates_keep_their_draw_indices_across_blocks() {
    let mut pattern = frequency_pattern();
    let trip = pattern.trips[0].clone();
    pattern.trips = (0..RECORDS_PER_CHECK * 3 + 1)
        .map(|i| {
            let mut t = trip.clone();
            t.service = u32::from(i % RECORDS_PER_CHECK == 0);
            t
        })
        .collect();
    for active in [[false, false], [false, true], [true, false], [true, true]] {
        let templates = Template::for_pattern(&pattern, &active, &CancelToken::new()).unwrap();
        let indices = pattern
            .trips
            .iter()
            .enumerate()
            .filter(|(_, t)| active[t.service as usize])
            .map(|(i, _)| i as u32);
        assert!(templates.iter().map(|t| t.index).eq(indices));
    }
    let stopped = CancelToken::new();
    stopped.cancel();
    assert!(matches!(
        Template::for_pattern(&pattern, &[true, true], &stopped),
        Err(RouteError::Cancelled)
    ));
}

#[test]
fn template_bounds_cover_every_shift_and_fall_back_on_wrap() {
    use crate::transit::layer::FrequencyEntry;
    let mut trip = frequency_pattern().trips[0].clone();
    trip.frequencies = vec![
        FrequencyEntry {
            start: 50,
            end: 120,
            headway: 60,
            exact: false,
        },
        FrequencyEntry {
            start: -5,
            end: 5,
            headway: 2,
            exact: true,
        },
    ];
    let mut bounds = |arrivals: Vec<i32>, departures: Vec<i32>| {
        trip.times = EventTimes::new(arrivals, departures);
        let t = Template::new(0, &trip, &CancelToken::new()).unwrap();
        t.earliest_arrival
    };
    assert_eq!(bounds(vec![-2, 7], vec![0, 12]), 2);
    assert_eq!(bounds(vec![0, 12, 10], vec![0, 23, 11]), i32::MIN);
    assert_eq!(bounds(vec![0, i32::MIN], vec![0, 1]), i32::MIN);
    assert_eq!(bounds(vec![0, 1, i32::MAX], vec![0, 1, i32::MAX]), i32::MIN);
}
