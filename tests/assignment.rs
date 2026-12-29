//! Conservation checks against explicit passenger itineraries.
use serde_json::{Value, json};
use viafold::{
    AssignmentRequest, AssignmentRow, CancelToken, Demand, Engine, RouteFilter, RouteKey,
    TravelMode, kernel as k,
};

const LINE: &[u8] = include_bytes!("fixtures/fixture.zip");
fn build(files: &[(&str, &[u8])]) -> Engine {
    let g = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        files,
        &Default::default(),
    )
    .unwrap();
    Engine::new(k::Network::from_bytes(&g.to_bytes()).unwrap()).unwrap()
}
fn graph(file: &[u8]) -> Engine {
    build(&[("line.zip", file)])
}

fn request() -> AssignmentRequest {
    serde_json::from_value(json!({
        "query":{"date":20260715,"at_s":[28500,28800],
            "origins":[[-77.05,38.9],[-77.04,38.905]],
            "destinations":[[-77.03,38.91],[-77.04,38.905],[-77.05,38.9],[0.0,0.0]],
            "limits":{"walk_minutes":3,"rides":2,"trip_minutes":60}
        },
        "demand":[{"origin":0,"destination":0,"passengers":12.5}],
        "by_trip":true,"by_pair":true
    }))
    .unwrap()
}
fn demand(o: usize, d: usize, s: usize, n: f64) -> Demand {
    Demand {
        origin: o,
        destination: d,
        sample: s,
        passengers: n,
    }
}
fn rows(net: &Engine, q: &AssignmentRequest) -> Vec<Value> {
    let mut out = vec![];
    net.assign(q, |r| {
        out.push(serde_json::to_value(r).unwrap());
        Ok(())
    })
    .unwrap();
    assert_eq!(out.last().unwrap()["kind"], "summary");
    out
}
fn kind<'a>(rows: &'a [Value], name: &str) -> Vec<&'a Value> {
    rows.iter().filter(|v| v["kind"] == name).collect()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-10 * b.abs().max(1.), "{a} {b}");
}
fn groups() -> AssignmentRequest {
    let mut q = request();
    q.demand.extend([
        demand(0, 1, 0, 1.25),
        demand(0, 0, 0, 0.5),
        demand(1, 0, 0, 4.),
        demand(0, 2, 0, 3.),
        demand(0, 3, 0, 7.),
        demand(0, 0, 1, 2.),
    ]);
    q
}

#[test]
fn weighted_demand_is_conserved_at_transfers_and_along_each_route() {
    let net = graph(LINE);
    let q = groups();
    let result = rows(&net, &q);
    let summary = result.last().unwrap();
    assert_eq!(summary["requested"], 30.25);
    assert_eq!(summary["transit"], 18.25);
    assert_eq!(summary["direct"], 3.);
    assert_eq!(summary["unreachable"], 9.);
    assert_eq!(summary["estimates_required"], 0.);
    assert_eq!(summary["transfers"], 13.);
    assert_eq!(summary["boardings"], 31.25);
    let pairs = kind(&result, "pair");
    assert_eq!(pairs.len(), q.demand.len());
    assert_eq!(pairs[0]["journey"]["boardings"], 2);
    assert_eq!(pairs[0]["riding_s"], 1500);
    assert_eq!(pairs[0]["waiting_s"], 599);
    assert_eq!(pairs[4]["journey"]["boardings"], 0);
    assert_eq!(pairs[4]["waiting_s"], 0);
    assert_eq!(pairs[5]["waiting_s"], Value::Null);
    let stops = kind(&result, "stop");
    let x = stops.iter().find(|r| r["stop"] == "X").unwrap();
    assert_eq!(x["alightings"], 14.25);
    assert_eq!(x["transfers_in"], 13.);
    assert_eq!(x["first_boardings"], 4.);
    assert_eq!(x["boardings"], 17.);
    let segments = kind(&result, "segment");
    let trips = kind(&result, "trip");
    let routes = kind(&result, "route");
    assert_eq!((segments.len(), trips.len(), routes.len()), (2, 2, 2));
    let full = k::transit_patterns(net.network(), false).unwrap();
    let mut km = 0.;
    for segment in segments {
        let route = segment["route"].as_str().unwrap();
        let trip = trips.iter().find(|t| t["route"] == route).unwrap();
        let total = routes.iter().find(|r| r["route"] == route).unwrap();
        let mut expected = segment.clone();
        expected.as_object_mut().unwrap().remove("kind");
        assert_eq!(total["peak"], expected);
        assert_eq!(trip["load"], segment["load"]);
        let weight = if route == "R1" { 14.25 } else { 17. };
        assert_eq!(segment["load"], weight);
        let at = full
            .pattern_stops
            .pattern
            .iter()
            .position(|&id| id == segment["pattern"].as_u64().unwrap() as u32)
            .unwrap();
        let distance = full.pattern_stops.shape_dist[at + 1].unwrap();
        assert_eq!(segment["distance_m"], distance);
        near(
            total["passenger_km"].as_f64().unwrap(),
            weight * distance / 1000.,
        );
        km += weight * distance / 1000.;
    }
    near(summary["passenger_km"].as_f64().unwrap(), km);
    near(
        summary["passenger_hours"].as_f64().unwrap(),
        (14.25 * 600. + 17. * 900.) / 3600.,
    );
}

#[test]
fn sparse_budget_and_threads_cannot_reorder_or_change_results() {
    let net = graph(LINE);
    let mut q = groups();
    let before = rows(&net, &q);
    for workers in [1, 3] {
        for budget in [1, 2, 4, 65536] {
            q.query.cell_budget = budget;
            q.query.limits.threads = workers;
            assert_eq!(rows(&net, &q), before);
        }
    }
    q.by_pair = false;
    q.by_trip = false;
    let pooled: Vec<_> = before
        .into_iter()
        .filter(|v| v["kind"] != "pair" && v["kind"] != "trip")
        .collect();
    assert_eq!(rows(&net, &q), pooled);
    // More than sixteen million possible pairs, still seven input records.
    q.query.origins.resize(4096, q.query.origins[0]);
    q.query.destinations.resize(4096, q.query.destinations[0]);
    q.query.cell_budget = 1;
    q.demand[0].origin = 4095;
    q.demand[0].destination = 4095;
    assert_eq!(rows(&net, &q), pooled);
}

#[test]
fn linked_trips_keep_their_own_loads_and_charge_dwell_once() {
    let net = graph(include_bytes!("fixtures/through.zip"));
    let mut q = request();
    q.query.limits.rides = 1;
    q.query.arrive_by = true;
    q.query.at_s = vec![30601];
    let result = rows(&net, &q);
    assert_eq!(result[0]["journey"]["departure_s"], 28858);
    assert_eq!(result[0]["riding_s"], 1680);
    assert_eq!(result[0]["waiting_s"], 61);
    let stops = kind(&result, "stop");
    assert_eq!(stops.len(), 2);
    assert!(!stops.iter().any(|v| v["stop"] == "H:1"));
    let second = *kind(&result, "route")
        .iter()
        .find(|v| v["route"] == "L:2")
        .unwrap();
    assert_eq!(second["continuations"], 12.5);
    assert_eq!(second["boardings"], 0.);
    near(
        second["passenger_hours"].as_f64().unwrap(),
        12.5 * 1080. / 3600.,
    );
    let summary = result.last().unwrap();
    assert_eq!(summary["boardings"], 12.5);
    assert_eq!(summary["transfers"], 0.);
    near(
        summary["passenger_hours"].as_f64().unwrap(),
        12.5 * 1680. / 3600.,
    );
}

#[test]
fn trip_rows_keep_gtfs_dates_departures_and_loop_positions() {
    let mut q = request();
    let net = graph(include_bytes!("fixtures/through_night.zip"));
    q.query.date = 20260717;
    q.query.at_s = vec![86100];
    q.query.limits.adjacent_days = true;
    let data = rows(&net, &q);
    let trips = kind(&data, "trip");
    let east = *trips.iter().find(|v| v["route"] == "L:2").unwrap();
    assert_eq!(east["service_date"], 20260718);
    assert_eq!(east["departure_s"], 600);
    assert_eq!(east["start_s"], 600);
    let west = *trips.iter().find(|v| v["route"] == "L:1").unwrap();
    assert_eq!(west["service_date"], 20260717);
    assert!(west["departure_s"].as_i64().unwrap() >= 86400);

    let net = graph(include_bytes!("fixtures/loop.zip"));
    let mut q = request();
    q.query.at_s = vec![29000];
    let data = rows(&net, &q);
    let trip = kind(&data, "trip")[0];
    assert_eq!(trip["position"], 2);
    assert_eq!(trip["from_sequence"], 42);
    assert_eq!(trip["to_sequence"], 100);
    assert_eq!(trip["start_s"], 28800);
    assert_eq!(trip["departure_s"], 29310);
}

#[test]
fn frequency_templates_do_not_invent_individual_vehicle_departures() {
    let mut q = request();
    q.demand = vec![demand(0, 1, 0, 3.), demand(0, 1, 1, 8.)];
    let net = graph(include_bytes!("fixtures/exact_frequency.zip"));
    let data = rows(&net, &q);
    let runs = kind(&data, "trip");
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["start_s"], 28800);
    assert_eq!(runs[1]["start_s"], 29100);
    assert_eq!(runs[1]["load"], 8.);
    assert_eq!(kind(&data, "segment")[0]["load"], 11.);
    assert_eq!(runs[0]["expected"], false);

    let net = graph(include_bytes!("fixtures/headway_dwell.zip"));
    let strict = rows(&net, &q);
    assert!(kind(&strict, "trip").is_empty());
    assert_eq!(strict.last().unwrap()["estimates_required"], 11.);
    assert_eq!(strict.last().unwrap()["transit"], 0.);
    q.query.allow_estimates = true;
    let data = rows(&net, &q);
    let runs = kind(&data, "trip");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["expected"], true);
    assert_eq!(runs[0]["departure_s"], Value::Null);
    assert_eq!(runs[0]["start_s"], Value::Null);
    assert_eq!(runs[0]["load"], 11.);
    assert_eq!(data.last().unwrap()["estimated"], 11.);

    q.query.policy.frequency_wait = viafold::FrequencyWait::FullHeadway;
    q.query.policy.board_slack_s = 0;
    let full = rows(&net, &q);
    let pairs = kind(&full, "pair");
    assert_eq!(pairs[0]["journey"]["arrival_s"], 29_402);
    assert_eq!(pairs[1]["journey"]["arrival_s"], 29_702);
    let runs = kind(&full, "trip");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["start_s"], Value::Null);
    assert_eq!(runs[0]["load"], 11.);
}

#[test]
fn identical_trip_and_stop_ids_in_distinct_feeds_stay_separate() {
    let net = build(&[("a.zip", LINE), ("b.zip", LINE)]);
    let mut q = request();
    q.query.limits.route_filter = Some(RouteFilter::Include(vec![
        RouteKey {
            feed: "a".into(),
            route: "R1".into(),
        },
        RouteKey {
            feed: "b".into(),
            route: "R2".into(),
        },
    ]));
    // Coincident coordinates alone do not authorize a zero-length change
    // between different feeds. These platforms have distinct street links.
    assert_eq!(rows(&net, &q)[0]["journey"]["status"], "unreachable");
    q.query.limits.walk_minutes = 5;
    let data = rows(&net, &q);
    let stops = kind(&data, "stop");
    let x: Vec<_> = stops.iter().filter(|row| row["stop"] == "X").collect();
    assert_eq!(x.len(), 2);
    assert_eq!(x[0]["feed"], "a");
    assert_eq!(x[0]["alightings"], 12.5);
    assert_eq!(x[1]["feed"], "b");
    assert_eq!(x[1]["transfers_in"], 12.5);
    let runs = kind(&data, "trip");
    assert!(runs.iter().any(|r| r["trip"] == "T1" && r["feed"] == "a"));
    assert!(runs.iter().any(|r| r["trip"] == "T2" && r["feed"] == "b"));
}

#[test]
fn invalid_inputs_cancelled_search_and_closed_sink_have_no_success_summary() {
    let net = graph(LINE);
    let base = request();
    let fail = |q: &AssignmentRequest| {
        assert!(net.assign(q, |_| panic!("unexpected row")).is_err());
    };
    for weight in [0., -1., f64::INFINITY, f64::NAN] {
        let mut bad = base.clone();
        bad.demand[0].passengers = weight;
        fail(&bad);
    }
    for change in [
        (|q: &mut AssignmentRequest| q.demand.clear()) as fn(&mut AssignmentRequest),
        |q| q.demand[0].origin = 2,
        |q| q.demand[0].destination = 4,
        |q| q.demand[0].sample = 2,
        |q| q.query.mode = TravelMode::Walk,
        |q| q.query.origins.clear(),
        |q| q.query.at_s.clear(),
        |q| q.query.cell_budget = 0,
        |q| q.query.cell_budget = 65537,
        |q| q.query.at_s[1] = 100_000,
        |q| q.query.limits.threads = 0,
        |q| q.query.limits.trip_minutes = 0,
        |q| q.query.destinations[0] = viafold::Coordinate::new(0., 91.),
        |q| q.demand = vec![demand(0, 0, 0, f64::MAX); 2],
        |q| q.demand = vec![demand(0, 0, 0, 1.); 65537],
    ] {
        let mut bad = base.clone();
        change(&mut bad);
        fail(&bad);
    }
    let mut too_large = base.clone();
    too_large.demand[0].passengers = f64::MAX;
    fail(&too_large);
    let token = CancelToken::new();
    let mut count = 0;
    net.assign_with_cancel(&base, &token, |r| {
        assert!(!matches!(r, AssignmentRow::Summary(_)));
        count += 1;
        token.cancel();
        Ok(())
    })
    .unwrap_err();
    assert_eq!(count, 1);
    net.assign_with_cancel(&base, &token, |_| panic!())
        .unwrap_err();
    let mut count = 0;
    let err = net
        .assign(&base, |r| {
            count += 1;
            if matches!(r, AssignmentRow::Segment(_)) {
                Err("sink closed".into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
    assert_eq!(err, "sink closed");
    assert_eq!(count, 2);
    assert_eq!(rows(&net, &base).last().unwrap()["transit"], 12.5);
}

#[test]
fn one_origin_many_destinations_preserves_every_emitted_load() {
    let net = build(&[("a", LINE), ("b", include_bytes!("fixtures/through.zip"))]);
    let mut q = request();
    let points = q.query.destinations.clone();
    q.query.destinations = (0..64).map(|i| points[i % points.len()]).collect();
    q.demand.clear();
    for i in 0..64 {
        for (o, sample) in [(0, 0), (1, 0), (0, 1)] {
            q.demand.push(demand(o, i, sample, (i % 5 + 1) as f64 / 8.));
        }
    }
    q.query.cell_budget = 1;
    let single = rows(&net, &q);
    assert!(!kind(&single, "trip").is_empty());
    assert!(!kind(&single, "segment").is_empty());
    for workers in [1, 3] {
        q.query.limits.threads = workers;
        for budget in [64, 128, 4096] {
            q.query.cell_budget = budget;
            assert_eq!(rows(&net, &q), single);
        }
    }
}

#[path = "assignment/capacity.rs"]
mod capacity;

#[path = "assignment/frequency.rs"]
mod frequency;
