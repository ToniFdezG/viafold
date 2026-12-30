//! Public, low-level Rust operations on the same small network.
//! The kernel takes (latitude, longitude), unlike the GeoJSON interface.
use std::sync::Arc;
use viafold::kernel::{
    self as k, HeadwayPeriod, Network, NewStop, StretchTimes, TransitModification as Change,
    TransitParams,
};

#[path = "native/fare_feeds.rs"]
mod fare_feeds;

const DAY: u32 = 20260715;
const A: (f64, f64) = (38.900, -77.050);
const X: (f64, f64) = (38.905, -77.040);
const B: (f64, f64) = (38.910, -77.030);

fn network(feed: &[u8]) -> Network {
    k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("city.zip", feed)],
        &k::BuildOptions::default(),
    )
    .unwrap()
}

fn base() -> Network {
    network(include_bytes!("fixtures/fixture.zip"))
}

fn query() -> TransitParams {
    let mut p = TransitParams::default();
    p.date = DAY;
    p.departure_time = 28500;
    p.time_window = 1;
    p.max_walk_time = 5;
    p.max_trip_duration = 60;
    p.draws_per_minute = 1;
    p.max_rides = 2;
    p.n_threads = 1;
    p.seed = Some(1729);
    p
}

fn travel(net: &Network, p: &TransitParams) -> Vec<Option<u32>> {
    k::transit_travel_time_matrix(net, &[A], &[X, B], p)
        .unwrap()
        .row(0)
        .to_vec()
}

#[test]
fn isolated_scenarios_survive_round_trips() {
    let net = base();
    let before = net.to_bytes();
    let times = |n: &Network| travel(n, &query());
    assert_eq!(times(&net), [Some(15), Some(35)]);
    let derived = k::apply_transit_scenario(&net, &[Change::remove_trips(["R2"])]).unwrap();
    assert_eq!(times(&derived), [Some(15), None]);
    assert_eq!(k::transit_scenario_summary(&derived).trips_after, [0]);
    let faster = k::apply_transit_scenario(&net, &[Change::adjust_speed(["R2"], 1.5)]).unwrap();
    assert_eq!(times(&faster), [Some(15), Some(30)]);
    let frequency = network(include_bytes!("fixtures/headways.zip"));
    let more =
        k::apply_transit_scenario(&frequency, &[Change::scale_frequency(["R1"], 2.0)]).unwrap();
    let delta = k::transit_scenario_summary(&more);
    assert!(delta.departures_before[0] < delta.departures_after[0]);
    assert!(
        k::apply_transit_scenario(
            &net,
            &[Change::add_stops([NewStop::new("city:A", A.0, A.1)])]
        )
        .is_err()
    );
    assert!(
        k::apply_transit_scenario(&net, &[Change::add_stops([NewStop::new("offset", 0., 0.)])])
            .is_err()
    );
    assert!(k::apply_transit_scenario(&net, &[Change::adjust_speed(["R2"], 0.)]).is_err());
    let by_road = k::apply_transit_scenario(
        &net,
        &[Change::add_route(
            "By road",
            ["city:A", "city:B"],
            [HeadwayPeriod::new(28000, 32000, 120)],
            StretchTimes::Speed(30.),
        )],
    )
    .unwrap();
    assert!(times(&by_road)[1].unwrap() < 15);
    let add = k::apply_transit_scenario(
        &net,
        &[
            Change::add_stops([NewStop::new("M", 38.903, -77.045)]),
            Change::add_route(
                "Rapid",
                ["city:A", "M", "city:B"],
                [HeadwayPeriod::new(28000, 32000, 120)],
                StretchTimes::Times(vec![100, 120]),
            ),
            Change::reroute(
                ["R1"],
                "city:A",
                "city:X",
                ["M"],
                StretchTimes::Times(vec![200, 400]),
            ),
        ],
    )
    .unwrap();
    let summary = k::transit_scenario_summary(&add);
    assert_eq!(summary.stops_added.iter().sum::<u32>(), 1);
    let restored = Network::from_bytes(&add.to_bytes()).unwrap();
    assert_eq!(times(&restored), times(&add));
    assert_eq!(summary, k::transit_scenario_summary(&restored));
    assert!(times(&add)[1].unwrap() < 10);
    assert_eq!(before, net.to_bytes());
}

#[test]
fn fare_thresholds_and_sorted_frontiers() {
    let net = base();
    for by in ["MODE", "AGENCY_ID", "AGENCY_NAME", "GENERIC"] {
        let fare = k::setup_fare_structure(&net, 2.50, by).unwrap();
        fare.validate_for(&net).unwrap();
        let data = k::write_fare_structure(&fare).unwrap();
        assert_eq!(k::read_fare_structure(&data, "UTF-8").unwrap(), fare);
        assert!(k::read_fare_structure(&data[..data.len() / 2], "UTF-8").is_err());
        assert!(k::read_fare_structure(&data, "unknown-encoding").is_err());
        let mut p = query();
        p.fare_structure = Some(Arc::new(fare));
        let frontier =
            k::pareto_frontier(&net, &[A], &[X, B], &p, &[0., 2.49, 2.50, 4.99, 5.00]).unwrap();
        // A single seeded departure sampled *within* the minute differs
        // from the exact start of minute used by the unpriced matrix.
        assert_eq!(frontier.rows.len(), 2);
        for (row, t) in frontier.rows.iter().zip([14, 34]) {
            assert_eq!(row.monetary_cost, 2.50);
            assert_eq!(row.travel_time, t);
        }
        p.max_fare = 2.49;
        assert_eq!(travel(&net, &p), [None, None]);
        p.max_fare = 2.50;
        assert_eq!(travel(&net, &p), [Some(14), Some(34)]);
        Arc::make_mut(p.fare_structure.as_mut().unwrap()).max_discounted_transfers = 0.;
        assert_eq!(travel(&net, &p), [Some(14), None]);
        p.max_fare = 5.;
        assert_eq!(travel(&net, &p), [Some(14), Some(34)]);
        let invalid = Arc::make_mut(p.fare_structure.as_mut().unwrap());
        invalid.fares_per_type[0].fare = f64::NAN;
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn transit_batches_keep_the_sampling_clock_and_fare_policy_separate() {
    let net = base();
    let mut p = query();
    for priced in [false, true] {
        if priced {
            p.fare_structure = Some(Arc::new(
                k::setup_fare_structure(&net, 2.50, "GENERIC").unwrap(),
            ));
            p.max_fare = 2.50;
        }
        let mut batch = k::TransitBatch::new(&net, &[A], &[X, B], &p)
            .unwrap()
            .reuse_access();
        for start in [28500, 28800, 27423, 29711, 28500] {
            let mut independent = p.clone();
            independent.departure_time = start;
            let actual = batch.matrix(start, 0..1).unwrap();
            assert_eq!(actual.row(0), travel(&net, &independent));
            if !priced && start == 28500 {
                assert_eq!(actual.row(0), [Some(15), Some(35)]);
            }
            if start == 28800 {
                assert_eq!(actual.row(0), [None, None]);
            }
        }
    }
}

#[test]
fn seeded_fare_draws_are_private_to_each_origin_and_window() {
    let source = network(include_bytes!("fixtures/headways.zip"));
    let net = Network::from_bytes(&source.to_bytes()).unwrap();
    let mut fares = k::setup_fare_structure(&net, 2.50, "GENERIC").unwrap();
    fares.max_discounted_transfers = 0.;
    let mut p = query();
    p.fare_structure = Some(Arc::new(fares));
    p.time_window = 3;
    p.draws_per_minute = 4;
    p.percentiles = vec![90, 10, 50, 50];
    let origins = [A, X, A, B];
    let targets = [X, B, (0., 0.)];
    for seed in [17, 1729] {
        p.seed = Some(seed);
        for cap in [2.49, 2.50, 5.] {
            p.max_fare = cap;
            let mut parallel = p.clone();
            parallel.n_threads = 4;
            parallel.cancel = k::CancelToken::new();
            let mut batch = k::TransitBatch::new(&net, &origins, &targets, &parallel)
                .unwrap()
                .reuse_access();
            let mut first = None;
            for start in [28_500, 60_000, 29_317, 28_500] {
                let mut serial = p.clone();
                serial.departure_time = start;
                let reference =
                    k::transit_travel_time_matrix(&source, &origins, &targets, &serial).unwrap();
                let actual = batch.matrix(start, 0..4).unwrap();
                assert_eq!(actual.percentiles(), [10, 50, 50, 90]);
                assert_eq!(actual.row(0), actual.row(2));
                for (i, row) in actual.rows().enumerate() {
                    assert_eq!(row, reference.row(i));
                    assert_eq!(&row[8..], &[None; 4]);
                    for pair in row.chunks_exact(4) {
                        assert_eq!(pair[1], pair[2]);
                    }
                }
                let middle = batch.matrix(start, 1..3).unwrap();
                assert_eq!(middle.row(0), actual.row(1));
                assert_eq!(middle.row(1), actual.row(2));
                if start == 28_500 {
                    let row = actual.row(0);
                    assert_eq!(row[0].is_some(), cap >= 2.50);
                    assert_eq!(first.get_or_insert_with(|| row.to_vec()).as_slice(), row);
                }
            }
            parallel.cancel.cancel();
            assert!(matches!(
                batch.matrix(28_500, 0..4),
                Err(k::RouteError::Cancelled)
            ));
        }
    }
}

#[test]
fn expanded_tracks_each_ride_and_departure() {
    let net = base();
    let mut p = query();
    p.time_window = 3;
    let expanded = k::expanded_travel_time_matrix(&net, &[A], &[X, B], &p).unwrap();
    assert_eq!(expanded.n_rows(), 6);
    for (index, row) in expanded.origin(0).iter().enumerate() {
        let minute = index % 3;
        let trip = row.trip.as_ref().unwrap();
        assert_eq!(row.to, index as u32 / 3);
        assert_eq!(row.departure, 28500 + 60 * minute as i32);
        assert_eq!(trip.n_rides, 1 + row.to);
        assert_eq!(trip.routes, if index < 3 { "R1" } else { "R1|R2" });
        assert_eq!(
            trip.total_time,
            15. + 20. * f64::from(row.to) - minute as f64
        );
    }
    assert!(k::arrival_travel_time_matrix(&net, &[A], &[B], &p).is_err());
    (p.date, p.departure_time) = k::arrival_departure(DAY, 30601, 60).unwrap();
    p.time_window = p.max_trip_duration;
    let arrive = k::arrival_travel_time_matrix(&net, &[A], &[X, B], &p).unwrap();
    assert_eq!(arrive.n_rows(), 2);
    // Latest sampled departure on the minute grid relative to the deadline.
    assert_eq!(arrive.origin(0)[1].departure, 28681);
    assert_eq!(arrive.origin(0)[1].trip.as_ref().unwrap().routes, "R1|R2");
    assert_eq!(
        k::arrival_departure(20260301, 30, 1).unwrap(),
        (20260228, 86370)
    );
    assert_eq!(
        k::arrival_departure(20240301, 30, 1).unwrap(),
        (20240229, 86370)
    );
    p.cancel.cancel();
    assert!(matches!(
        k::expanded_travel_time_matrix(&net, &[A], &[X, B], &p),
        Err(k::RouteError::Cancelled)
    ));
}

#[test]
fn public_inspection_matches_the_original_calendar_and_stop_ids() {
    let net = base();
    let a = k::transit_stops(&net);
    assert_eq!(a.stop_id, ["city:A", "city:B", "city:X"]);
    assert!(a.linked_to_street.iter().all(|v| *v));
    let vertices = k::street_vertices(&net);
    assert_eq!(vertices.lat.len(), vertices.index.len());
    let calendar = k::transit_service_dates(&net).unwrap();
    assert!(calendar.contains(&DAY));
    assert!(calendar.windows(2).all(|x| x[0] < x[1]));
    let routes = k::transit_routes(&net).unwrap();
    assert_eq!(routes.route_id, ["R1", "R2"]);
    assert!(routes.geometry(0).len() >= 2);
    let patterns = k::transit_patterns(&net, true).unwrap();
    assert_eq!(patterns.patterns.route_id, routes.route_id);
    assert_eq!(patterns.trips.trip_id, ["T1", "T2"]);
    assert_eq!(
        patterns.stop_times.unwrap().departure,
        [28800, 29400, 29700, 30600]
    );
    assert!(
        k::transit_patterns(&net, false)
            .unwrap()
            .stop_times
            .is_none()
    );
    assert!(k::gtfs_errors("test.zip", b"bad zip").is_err());
}

#[test]
fn fares_cannot_unlock_a_closed_stop_or_forbid_staying_aboard() {
    let net = network(include_bytes!("fixtures/pass_through.zip"));
    let mut p = query();
    for priced in [false, true] {
        if priced {
            p.fare_structure = Some(Arc::new(
                k::setup_fare_structure(&net, 2.5, "GENERIC").unwrap(),
            ));
            p.max_fare = 2.50;
        }
        let m = k::transit_travel_time_matrix(&net, &[A, B, X], &[A, B, X], &p).unwrap();
        for (i, j) in [(0, 1), (1, 0)] {
            assert!(m.row(i)[j].is_some(), "through ride {i}, priced={priced}");
            assert!(m.row(i)[2].is_none(), "alighting from {i}, priced={priced}");
            assert!(m.row(2)[j].is_none(), "boarding to {j}, priced={priced}");
        }
    }
}

#[test]
fn fare_keys_preserve_punctuation_and_optional_display_names() {
    let net = network(include_bytes!("fixtures/pass_through.zip"));
    let mut fares = k::setup_fare_structure(&net, 2.50, "GENERIC").unwrap();
    fares.validate_for(&net).unwrap();
    fares.fares_per_route[0].agency_name = Some("NA".into());
    fares.fares_per_route[1].agency_name = Some("  Reserved ! ".into());
    assert_eq!(
        k::read_fare_structure(&k::write_fare_structure(&fares).unwrap(), "UTF-8").unwrap(),
        fares
    );

    // Both keys would serialize to ops:L:1 with a colon delimiter.
    let mut other = fares
        .fares_per_route
        .iter()
        .find(|f| f.route_id.as_deref() == Some("L:1"))
        .unwrap()
        .clone();
    other.agency_id = Some("ops:L".into());
    other.route_id = Some("1".into());
    other.route_fare = 10.00;
    fares.fares_per_route.push(other.clone());
    fares.fares_per_type[0].use_route_fare = true;
    fares.validate_for(&net).unwrap();
    let mut p = query();
    p.fare_structure = Some(Arc::new(fares.clone()));
    p.max_fare = 2.50;
    assert!(travel(&net, &p)[1].is_some());
    other.route_fare = 0.01;
    fares.fares_per_route.push(other);
    assert!(fares.validate().is_err());
    fares.fares_per_route.pop();
    let r = &mut fares.fares_per_route[0];
    r.route_long_name = None;
    r.route_short_name = None;
    assert!(fares.validate().is_err());
}
