//! GTFS linked trips share one boarding while preserving vehicle identities.
use viafold::kernel::{self as k, TripUpdate};
use viafold::{Engine, Leg, MatrixRequest, RouteRequest};

const DAY: u32 = 20260715;
const THROUGH: &[u8] = include_bytes!("fixtures/through.zip");
const SPLIT: &[u8] = include_bytes!("fixtures/split.zip");

fn build(files: &[(&str, &[u8])]) -> Result<Engine, String> {
    let source = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        files,
        &Default::default(),
    )
    .map_err(|e| e.to_string())?;
    Engine::new(source)
}

fn copy(base: &Engine) -> Engine {
    let bytes = base.network().to_bytes();
    let result = Engine::new(k::Network::from_bytes(&bytes).unwrap()).unwrap();
    assert_eq!(bytes, result.network().to_bytes());
    result
}

fn request() -> RouteRequest {
    serde_json::from_str(
        r#"{
        "origin":[-77.05,38.9],"destination":[-77.03,38.91],
        "at_s":28500,"date":20260715,
        "limits":{"walk_minutes":3,"trip_minutes":60,"rides":1}
    }"#,
    )
    .unwrap()
}

fn matrix(net: &Engine, q: &RouteRequest) -> Vec<Option<u32>> {
    let m: MatrixRequest = serde_json::from_value(serde_json::json!({
        "date":q.date,"departures_s":[q.at_s],
        "origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],
        "limits":{"walk_minutes":3,"trip_minutes":60,"rides":1,"adjacent_days":q.limits.adjacent_days}
    })).unwrap();
    let mut values = Vec::new();
    net.matrix(&m, |r| {
        values.extend_from_slice(r.minutes);
        Ok(())
    })
    .unwrap();
    values
}

/// Compare the shared deadline scan with the detailed route and its
/// forward proof. The first deadline is just before the expected exit.
fn verify_linked_deadlines(net: &Engine, q: &RouteRequest, arrival: u32) {
    use viafold::{JourneyCell, JourneyMatrixRequest};
    let mut limits = q.limits.clone();
    limits.threads = 1;
    let matrix = JourneyMatrixRequest {
        mode: q.mode,
        date: q.date,
        at_s: vec![arrival - 1, arrival, arrival + 1, arrival],
        arrive_by: true,
        origins: vec![q.origin, q.destination, q.origin],
        destinations: vec![q.destination, q.origin],
        policy: q.policy.clone(),
        allow_estimates: q.allow_estimates,
        limits,
        cell_budget: 24,
    };
    let mut cells = Vec::new();
    net.journey_matrix(&matrix, |row| {
        if row.origin != 1 {
            cells.push(row.cells[0]);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(cells.len(), 8);
    assert_eq!(cells[..4], cells[4..]);
    for (&deadline, &cell) in matrix.at_s.iter().zip(&cells) {
        let mut req = q.clone();
        req.arrive_by = true;
        req.at_s = deadline;
        let trip = net.route(&req).unwrap();
        if deadline < arrival {
            assert!(trip.is_none());
            assert_eq!(cell, JourneyCell::Unreachable);
            continue;
        }
        let trip = trip.unwrap();
        assert_eq!(trip.arrival_s, arrival);
        assert!(
            matches!(cell,JourneyCell::Found {departure_s, arrival_s, boardings:1, ..}
            if departure_s == trip.departure_s && arrival_s == arrival)
        );
        req.arrive_by = false;
        req.at_s = trip.departure_s;
        assert_eq!(net.route(&req).unwrap().unwrap().arrival_s, arrival);
        req.at_s += 1;
        assert!(
            net.route(&req)
                .unwrap()
                .is_none_or(|next| next.arrival_s > deadline)
        );
    }
}

fn rides(c: &viafold::Candidate) -> Vec<&viafold::model::TransitLeg> {
    c.journey
        .legs
        .iter()
        .filter_map(|l| match l {
            Leg::Transit(t) => Some(t.as_ref()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_later_inbound_can_continue_where_an_earlier_one_cannot() {
    let base = build(&[
        ("line.zip", THROUGH),
        ("other.zip", include_bytes!("fixtures/weekday.zip")),
    ])
    .unwrap();
    for net in [&base, &copy(&base)] {
        let mut q = request();
        assert_eq!(matrix(net, &q), [Some(35)]);
        let trip = net.route(&q).unwrap().unwrap();
        assert_eq!(trip.arrival_s, 30601);
        assert_eq!(trip.journey.boardings, 1);
        assert_eq!(trip.journey.transfers, Some(0));
        assert_eq!(trip.journey.waiting_seconds, Some(419));
        assert_eq!(trip.journey.riding_seconds, Some(1680));
        assert_eq!(
            rides(&trip)
                .iter()
                .map(|t| {
                    let id = t.trip.as_ref().unwrap();
                    (id.feed.as_deref().unwrap(), id.id.as_str())
                })
                .collect::<Vec<_>>(),
            [("line", "A:2"), ("line", "B:1")]
        );
        let segments = rides(&trip);
        assert!(segments[1].stay_seated);
        assert_eq!(segments[1].onboard_dwell_seconds, Some(180));
        assert_eq!(segments[0].onboard_dwell_seconds, None);
        assert!(!trip.estimated);
        q.arrive_by = true;
        q.at_s = 30600;
        assert!(net.route(&q).unwrap().is_none());
        q.at_s += 1;
        let latest = net.route(&q).unwrap().unwrap();
        assert_eq!(latest.departure_s, 28858);
        q.arrive_by = false;
        q.at_s = latest.departure_s + 1;
        assert!(net.route(&q).unwrap().is_none());
    }
}

#[test]
fn reboarding_requires_another_ride_and_a_real_transfer() {
    let net = copy(&build(&[("operator.zip", include_bytes!("fixtures/reboard.zip"))]).unwrap());
    let mut q = request();
    assert_eq!(net.info().required_reboardings, 1);
    assert_eq!(net.info().through_trips, 0);
    assert!(net.route(&q).unwrap().is_none());
    assert_eq!(matrix(&net, &q), [None]);
    q.limits.rides = 2;
    q.at_s = 28800;
    let c = net.route(&q).unwrap().unwrap();
    assert_eq!(c.journey.boardings, 2);
    assert_eq!(c.journey.transfers, Some(1));
    assert_eq!(c.journey.riding_seconds, Some(1500));
}

#[test]
fn continuations_survive_closed_platforms_but_require_every_running_trip() {
    let base = copy(&build(&[("op.zip", SPLIT)]).unwrap());
    let mut q = request();
    let c = base.route(&q).unwrap().unwrap();
    assert_eq!(rides(&c).len(), 3);
    assert_eq!(
        rides(&c)
            .iter()
            .map(|t| (t.stay_seated, t.onboard_dwell_seconds))
            .collect::<Vec<_>>(),
        [(false, None), (true, Some(30)), (true, Some(0))]
    );
    assert_eq!(c.journey.boardings, 1);
    assert_eq!(c.arrival_s, 30601);
    assert_eq!(matrix(&base, &q), [Some(35)]);
    q.allow_estimates = true;
    for (trip, delay, arrival, cell) in [
        ("C:1", None, Some(31201), Some(45)),
        ("A:2", Some(30), Some(30601), Some(35)),
        ("A:2", Some(31), Some(31201), Some(45)),
        ("A:2", Some(61), None, None),
        ("A:2", None, None, None),
    ] {
        let update = TripUpdate {
            trip: trip.into(),
            delay_s: delay,
            cancelled: delay.is_none(),
            ..Default::default()
        };
        let changed =
            Engine::new(k::apply_trip_updates(base.network(), "op", DAY, &[update]).unwrap())
                .unwrap();
        assert_eq!(matrix(&changed, &q), [cell]);
        assert_eq!(changed.route(&q).unwrap().map(|c| c.arrival_s), arrival);
        if let Some(at) = arrival {
            verify_linked_deadlines(&changed, &q, at);
        }
    }
    assert_eq!(base.route(&q).unwrap().unwrap().arrival_s, 30601);
}

#[test]
fn crossing_midnight_requires_the_next_service_date() {
    let base = build(&[("night.zip", include_bytes!("fixtures/through_night.zip"))]).unwrap();
    let mut q = request();
    q.date = 20260717;
    q.at_s = 86100;
    q.limits.adjacent_days = true;
    let c = base.route(&q).unwrap().unwrap();
    assert_eq!(c.arrival_s, 87601);
    verify_linked_deadlines(&base, &q, 87601);
    assert_eq!(matrix(&base, &q), [Some(25)]);
    assert_eq!(c.journey.boardings, 1);
    let r = rides(&c);
    assert_eq!(r[0].service_date.as_deref(), Some("2026-07-17"));
    assert_eq!(r[1].service_date.as_deref(), Some("2026-07-18"));
    q.date = 20260721;
    assert!(base.route(&q).unwrap().is_none());
}

#[test]
fn reject_links_without_a_unique_valid_pair_of_terminal_calls() {
    for file in [
        include_bytes!("fixtures/duplicate_link.zip").as_slice(),
        include_bytes!("fixtures/wrong_endpoint.zip"),
        include_bytes!("fixtures/missing_trip.zip"),
    ] {
        assert!(build(&[("invalid.zip", file)]).is_err());
    }
}

#[test]
fn expanded_matrix_keeps_all_route_ids_in_one_boarding_round() {
    const A: (f64, f64) = (38.9, -77.05);
    const B: (f64, f64) = (38.91, -77.03);
    let mut p = k::TransitParams::default();
    p.date = DAY;
    p.departure_time = 28500;
    p.time_window = 10;
    p.max_walk_time = 3;
    p.max_trip_duration = 60;
    p.draws_per_minute = 1;
    p.max_rides = 1;
    p.n_threads = 2;
    p.seed = Some(17);
    for (feed, routes, count) in [(THROUGH, "L:1|L:2", 1), (SPLIT, "L:1|L:2|L:3", 3)] {
        let net = copy(&build(&[("line.zip", feed)]).unwrap());
        assert_eq!(net.info().through_trips, count);
        assert_eq!(net.info().unsupported_trip_links, 0);
        let rows = k::expanded_travel_time_matrix(net.network(), &[A, A], &[B], &p).unwrap();
        for origin in rows.origins() {
            for (i, row) in origin.iter().enumerate() {
                if i >= 6 {
                    assert!(row.trip.is_none());
                    continue;
                }
                let trip = row.trip.as_ref().unwrap();
                assert_eq!(trip.n_rides, 1);
                assert_eq!(trip.transfer_time, 0.0);
                assert_eq!(trip.routes, routes);
                assert_eq!(trip.ride_time, 28.0);
                assert_eq!(trip.total_time, 35. - i as f64);
            }
        }
    }
}

#[test]
fn fares_are_charged_at_boarding_even_without_a_transfer_discount() {
    const A: (f64, f64) = (38.9, -77.05);
    const B: (f64, f64) = (38.91, -77.03);
    let mut p = k::TransitParams::default();
    p.date = DAY;
    p.departure_time = 28500;
    p.time_window = 1;
    p.max_walk_time = 3;
    p.max_trip_duration = 60;
    p.draws_per_minute = 1;
    p.max_rides = 1;
    p.n_threads = 1;
    p.seed = Some(1729);
    for feed in [THROUGH, SPLIT] {
        let engine = copy(&build(&[("line.zip", feed)]).unwrap());
        let net = engine.network();
        let mut policy = k::setup_fare_structure(net, 2.50, "GENERIC").unwrap();
        policy.max_discounted_transfers = 0.;
        p.fare_structure = Some(std::sync::Arc::new(policy));
        p.max_fare = 2.49;
        assert_eq!(
            k::transit_travel_time_matrix(net, &[A], &[B], &p)
                .unwrap()
                .row(0),
            [None]
        );
        p.max_fare = 2.50;
        assert_eq!(
            k::transit_travel_time_matrix(net, &[A], &[B], &p)
                .unwrap()
                .row(0),
            [Some(34)]
        );
        let frontier = k::pareto_frontier(net, &[A], &[B], &p, &[0., 2.49, 2.50, 5.0]).unwrap();
        assert_eq!(frontier.rows.len(), 1);
        assert_eq!(frontier.rows[0].monetary_cost, 2.50);
    }
}

#[test]
fn the_vehicle_must_be_accessible_but_the_intermediate_platform_need_not_be() {
    use viafold::AccessProfile::{Standard, StepFree, Wheelchair};
    for (profile, expected) in [(Standard, 35u32), (StepFree, 45), (Wheelchair, 45)] {
        let mut options = k::BuildOptions::default();
        options.profile = profile;
        let net = k::build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("access.zip", include_bytes!("fixtures/through_access.zip"))],
            &options,
        )
        .unwrap();
        let net = copy(&Engine::new(net).unwrap());
        let mut q = request();
        let trip = net.route(&q).unwrap().unwrap();
        assert_eq!(trip.arrival_s, 28501 + expected * 60);
        assert_eq!(trip.journey.boardings, 1);
        assert_eq!(matrix(&net, &q), [Some(expected)]);
        if profile != Standard {
            let legs = rides(&trip);
            assert_eq!(legs[0].quality.wheelchair_alighting, Some(false));
            assert_eq!(legs[1].quality.wheelchair_boarding, Some(false));
            assert_eq!(legs[1].quality.wheelchair_accessible, Some(true));
        }
        for mode in ["BUS", "RAIL"] {
            q.limits.transit_modes = Some(vec![mode.into()]);
            assert!(net.route(&q).unwrap().is_none());
        }
    }
}

#[test]
fn a_headway_template_cannot_identify_the_linked_vehicle() {
    let graph =
        copy(&build(&[("line.zip", include_bytes!("fixtures/through_frequency.zip"))]).unwrap());
    assert_eq!(graph.info().through_trips, 0);
    assert_eq!(graph.info().unsupported_trip_links, 1);
    assert!(
        graph
            .warnings()
            .iter()
            .any(|w| w.contains("frequency templates"))
    );
    assert!(graph.route(&request()).unwrap().is_none());
    assert_eq!(matrix(&graph, &request()), [None]);
}

#[test]
fn shared_graph_keeps_fares_and_cancellation_local_to_the_caller() {
    const A: (f64, f64) = (38.9, -77.05);
    const B: (f64, f64) = (38.91, -77.03);
    let engine = copy(&build(&[("line.zip", SPLIT)]).unwrap());
    let net = engine.network();
    let mut policy = k::setup_fare_structure(net, 2.50, "GENERIC").unwrap();
    policy.max_discounted_transfers = 0.;
    let rates = std::sync::Arc::new(policy);
    let bytes = net.to_bytes();
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let start = &start;
            let rates = rates.clone();
            scope.spawn(move || {
                let mut options = k::TripOptionsParams::default();
                options.date = DAY;
                options.departure_time = 28500;
                options.time_window = 1;
                options.max_walk_time = 3;
                options.max_rides = 1;
                options.n_threads = 1;
                options.transit_modes = k::TransitMode::ALL.to_vec();
                options.fare_structure = Some(rates.clone());
                let mut matrix = k::TransitParams::default();
                matrix.date = DAY;
                matrix.departure_time = options.departure_time;
                matrix.time_window = 1;
                matrix.draws_per_minute = 1;
                matrix.seed = Some(1729);
                matrix.max_walk_time = 3;
                matrix.max_rides = 1;
                matrix.n_threads = 1;
                matrix.fare_structure = Some(rates);
                start.wait();
                for iteration in 0..4 {
                    let allowed = (worker + iteration) % 2 == 0;
                    options.max_fare = if allowed { 2.50 } else { 2.49 };
                    matrix.max_fare = options.max_fare;
                    let choices = k::trip_options(net, &[A], &[B], &options).unwrap();
                    let row = k::transit_travel_time_matrix(net, &[A], &[B], &matrix).unwrap();
                    assert_eq!(row.row(0), [allowed.then_some(34)]);
                    assert_eq!(choices[0].len(), usize::from(allowed));
                    if allowed {
                        let trip = choices[0][0].itinerary.as_ref().unwrap();
                        assert_eq!(trip.departure_s + trip.total_duration_s, 30601);
                        assert_eq!(trip.total_fare, Some(2.50));
                        let charges: Vec<_> = trip
                            .legs
                            .iter()
                            .filter(|l| l.pattern.is_some())
                            .map(|l| (l.stay_seated, l.cumulative_fare))
                            .collect();
                        assert_eq!(
                            charges,
                            [(false, Some(2.50)), (true, Some(2.50)), (true, Some(2.50))]
                        );
                    }
                    let mut cancelled = matrix.clone();
                    cancelled.cancel = k::CancelToken::new();
                    cancelled.cancel.cancel();
                    assert!(matches!(
                        k::transit_travel_time_matrix(net, &[A], &[B], &cancelled),
                        Err(k::RouteError::Cancelled)
                    ));
                }
            });
        }
    });
    assert_eq!(bytes, net.to_bytes());
}
