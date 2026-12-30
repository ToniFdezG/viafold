use super::*;
use crate::street::router::StreetEngine;

const ORIGINS: &[(f64, f64)] = &[(38.90, -77.05), (38.905, -77.04), (0., 0.), (38.91, -77.03)];

#[test]
fn plain_walks_do_not_materialize_a_mode_table() {
    let net = crate::test_support::transfer_network();
    let p = RouteParams {
        n_threads: 3,
        engine: StreetEngine::Search,
        ..Default::default()
    };
    let rows = StreetRows::new(net.street(), Mode::Walk, &p).unwrap();
    let times = rows.minutes(ORIGINS, ORIGINS).unwrap();
    assert_eq!(times[0], Some(0));
    assert!(times[8..12].iter().all(Option::is_none));
    assert!(rows.graph.arcs.get().is_none());
}

#[test]
fn plain_cycling_does_not_materialize_a_mode_table() {
    let net = crate::test_support::transfer_network();
    let p = RouteParams {
        n_threads: 2,
        engine: StreetEngine::Search,
        ..Default::default()
    };
    let rows = StreetRows::new(net.street(), Mode::Bicycle, &p).unwrap();
    let times = rows.minutes(ORIGINS, ORIGINS).unwrap();
    assert_eq!(times[0], Some(0));
    assert!(times[8..12].iter().all(Option::is_none));
    assert!(rows.graph.arcs.get().is_none());
}

#[test]
fn cycling_seconds_follow_directional_stress_slope_and_connector_rules() {
    use crate::street::flags::{ALLOWS_BIKE, ALLOWS_PEDESTRIAN, BIKE_LTS_4, LINK};
    let net = crate::test_support::transfer_network();
    let mut street = net.street().clone();
    for (i, f) in street.edge_flags.iter_mut().enumerate() {
        match i % 7 {
            0 => *f = (*f | ALLOWS_BIKE) & !ALLOWS_PEDESTRIAN,
            1 => *f = (*f | ALLOWS_PEDESTRIAN) & !ALLOWS_BIKE,
            2 => *f |= BIKE_LTS_4 | ALLOWS_PEDESTRIAN | ALLOWS_BIKE,
            3 => *f |= LINK,
            _ => {}
        }
    }
    street.edge_slope = (0..street.n_edges())
        .map(|i| if i % 3 == 0 { 0.3 } else { -0.65 })
        .collect();
    let pts: Vec<_> = (0..13)
        .map(|i| (38.9 + 0.001 * (i % 11) as f64, -77.05 + 0.0017 * i as f64))
        .collect();
    for max_lts in 1..=4 {
        for (bike_speed, minutes) in [(0.01, 1), (3.6, 20), (12., 1092), (42., 1093)] {
            let p = RouteParams {
                bike_speed,
                max_lts,
                max_trip_duration: minutes,
                n_threads: 2,
                ..Default::default()
            };
            compare_seconds(&street, Mode::Bicycle, &pts, &p);
        }
    }
}

#[test]
fn retained_hierarchies_need_no_repricing() {
    let net = crate::test_support::transfer_network();
    let p = RouteParams {
        n_threads: 2,
        engine: StreetEngine::Hierarchy,
        ..Default::default()
    };
    for mode in [Mode::Walk, Mode::Bicycle, Mode::Car] {
        let first = StreetRows::new(net.street(), mode, &p).unwrap();
        let expected = first.minutes(ORIGINS, ORIGINS).unwrap();
        assert!(expected.iter().any(Option::is_some));
        let hit = StreetRows::new(net.street(), mode, &p).unwrap();
        assert_eq!(hit.minutes(ORIGINS, ORIGINS).unwrap(), expected);
        assert!(hit.graph.arcs.get().is_none(), "{mode:?}");
    }
}

#[test]
fn cancellation_discards_the_last_destination_and_also_checks_empty_splits() {
    let net = crate::test_support::transfer_network();
    let p = RouteParams::default();
    let rows = StreetRows::new(net.street(), Mode::Walk, &p).unwrap();
    let links = rows.link(&ORIGINS[..1]).unwrap();
    let cancel = &p.cancel;
    let result = visit(&links, cancel, |_| Some(0), |_, _| cancel.cancel());
    assert_eq!(result, Err(crate::RouteError::Cancelled));
    let result = visit(
        &[None],
        cancel,
        |_| panic!("missing split"),
        |_, _| panic!("cancelled"),
    );
    assert_eq!(result, Err(crate::RouteError::Cancelled));
}

#[test]
fn reducers_preserve_walking_seconds_and_distant_unreachable_points() {
    let net = crate::test_support::transfer_network();
    let street = net.street();
    for (speed, minutes) in [(0.01, 1), (3.6, 20), (4.52, 1092), (4.52, 1093)] {
        let p = RouteParams {
            walk_speed: speed,
            max_trip_duration: minutes,
            n_threads: 2,
            ..Default::default()
        };
        compare_seconds(street, Mode::Walk, ORIGINS, &p);
    }
}

fn compare_seconds(street: &StreetNetwork, mode: Mode, points: &[(f64, f64)], p: &RouteParams) {
    let rows = StreetRows::new(street, mode, p).unwrap();
    let links = rows.link(points).unwrap();
    let actual = rows
        .seconds(points, &links, points.len(), None, |row, j, t| {
            row[j] = Some(t)
        })
        .unwrap();
    let graph = ModeGraph::new(street, mode, Speeds::new(p, mode), p.max_lts);
    let mut search = Search::new(street);
    let mut expected = Vec::new();
    for origin in &links {
        if let Some(origin) = origin {
            route(
                street,
                &graph,
                origin,
                p.max_trip_duration * 60,
                &mut search,
            );
            expected.extend(links.iter().map(|dest| {
                dest.as_ref()
                    .and_then(|d| time_to_point(street, &graph, origin, d, &search))
                    .map(|t| t.min(i64::from(i32::MAX - 1)) as i32)
            }));
        } else {
            expected.resize(expected.len() + links.len(), None);
        }
    }
    assert!(actual.iter().any(Option::is_some));
    assert_eq!(actual, expected);
}
