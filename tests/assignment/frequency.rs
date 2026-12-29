//! Conservation across pools, branches and sparse batches.
use super::{LINE, build, demand, graph, kind, near};
use serde_json::{Value, json};
use viafold::{
    CancelToken, Coordinate, Engine, FrequencyAssignmentRequest, FrequencyAssignmentRow,
    RouteFilter, RouteKey, TravelMode,
};

const FEED: &[u8] = include_bytes!("../fixtures/frequency_assignment.zip");
const EXAMPLE: &str = include_str!("../../examples/frequency-assignment.json");

fn request() -> FrequencyAssignmentRequest {
    serde_json::from_str(EXAMPLE).unwrap()
}
fn run(net: &Engine, q: &FrequencyAssignmentRequest) -> Vec<Value> {
    let mut out = Vec::new();
    net.assign_frequency(q, |r| {
        out.push(serde_json::to_value(r).unwrap());
        Ok(())
    })
    .unwrap();
    assert_eq!(out.last().unwrap()["kind"], "summary");
    assert!(kind(&out, "trip").is_empty());
    out
}

fn check_totals(data: &[Value]) {
    let at = |set: &str, key: &str| {
        kind(data, set)
            .iter()
            .map(|v| v[key].as_f64().unwrap())
            .sum::<f64>()
    };
    let t = data.last().unwrap();
    let value = |k: &str| t[k].as_f64().unwrap();
    near(
        value("requested"),
        value("transit") + value("direct") + value("unreachable"),
    );
    near(value("estimated"), value("transit"));
    near(value("transfers"), at("stop", "transfers_in"));
    near(value("boardings"), value("transit") + value("transfers"));
    near(value("boardings"), at("stop", "boardings"));
    near(value("boardings"), at("stop", "alightings"));
    near(value("boardings"), at("route", "boardings"));
    near(value("transit"), at("stop", "first_boardings"));
    near(value("passenger_hours"), at("route", "passenger_hours"));
    assert!(t.get("crowding").is_none());
    assert_eq!(value("estimates_required"), 0.);
}

#[test]
fn pooled_segments_match_individual_flows_and_keep_null_outcomes() {
    let net = graph(FEED);
    let mut q = request();
    q.query.origins.push(Coordinate::new(-77.04, 38.905));
    q.query
        .destinations
        .extend([q.query.origins[0], Coordinate::new(0., 0.)]);
    q.query.at_s.extend([28800, 32400]);
    q.demand = vec![
        demand(0, 0, 0, 7.5),
        demand(0, 2, 0, 3.),
        demand(0, 0, 1, 4.5),
        demand(0, 1, 0, 0.25),
        demand(1, 0, 0, 3.),
        demand(0, 0, 2, 1.25),
    ];
    let result = run(&net, &q);
    check_totals(&result);
    for (i, pair) in kind(&result, "pair").iter().enumerate() {
        assert_eq!(pair["index"], i);
        assert_eq!(pair["passengers"], q.demand[i].passengers);
        let journey = &pair["journey"];
        assert!(journey.get("departure_s").is_none() && journey.get("arrival_s").is_none());
        if i == 1 || i == 5 {
            assert_eq!(journey, &json!({"status":"unreachable"}));
        } else {
            assert_eq!(journey["estimated"], i != 3);
            near(
                journey["total_s"].as_f64().unwrap(),
                ["waiting_s", "walking_s", "riding_s"]
                    .iter()
                    .map(|&field| journey[field].as_f64().unwrap())
                    .sum(),
            );
        }
    }
    let mut segments = kind(&result, "segment")
        .into_iter()
        .map(|r| {
            (
                r["route"].as_str().unwrap(),
                r["position"].as_u64().unwrap(),
                r["load"].as_f64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    segments.sort_by_key(|r| (r.0, r.1));
    assert_eq!(
        segments,
        [("L:1", 0, 4.), ("L:2", 0, 15.), ("M", 0, 8.), ("M", 1, 8.)]
    );
    let s = result.last().unwrap();
    assert_eq!(s["transit"], 15.);
    assert_eq!(s["unreachable"], 4.25);
    assert_eq!(s["direct"], 0.25);
    assert_eq!(s["boardings"], 27.);
    near(
        s["passenger_hours"].as_f64().unwrap(),
        (12. * 1540. + 3. * 900.) / 3600.,
    );
    for budget in [1, 2, 3, 4096] {
        q.query.cell_budget = budget;
        q.query.limits.threads = if budget == 1 { 1 } else { 4 };
        assert_eq!(run(&net, &q), result);
    }
    q.by_pair = false;
    assert_eq!(run(&net, &q), result[q.demand.len()..]);
}

#[test]
fn pooled_continuations_do_not_create_platform_movements() {
    for feed in [
        include_bytes!("../fixtures/split.zip").as_slice(),
        include_bytes!("../fixtures/through.zip").as_slice(),
    ] {
        let net = graph(feed);
        let mut q = request();
        q.query.limits.rides = 1;
        let result = run(&net, &q);
        check_totals(&result);
        let stops = kind(&result, "stop");
        assert_eq!(stops.len(), 2);
        assert_eq!(
            (stops[0]["stop"].as_str(), stops[1]["stop"].as_str()),
            (Some("A"), Some("B"))
        );
        let legs = kind(&result, "segment");
        assert!(legs.iter().all(|l| l["load"] == 12.));
        let riders = kind(&result, "route")
            .into_iter()
            .map(|v| v["continuations"].as_f64().unwrap())
            .sum::<f64>();
        near(riders, 12. * (legs.len() - 1) as f64);
        assert_eq!(result[0]["journey"]["riding_s"], 1680.);
        assert_eq!(result.last().unwrap()["transfers"], 0.);
    }
}

#[test]
fn transfer_platforms_remain_scoped_across_feeds() {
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
    assert_eq!(run(&net, &q)[0]["journey"]["status"], "unreachable");
    q.query.limits.walk_minutes = 5;
    let data = run(&net, &q);
    check_totals(&data);
    let x = kind(&data, "stop")
        .into_iter()
        .filter(|v| v["stop"] == "X")
        .collect::<Vec<_>>();
    assert_eq!(x.len(), 2);
    assert_eq!(x[0]["feed"], "a");
    assert_eq!(x[0]["alightings"], 12.);
    assert_eq!(x[1]["feed"], "b");
    assert_eq!(x[1]["transfers_in"], 12.);
}

#[test]
fn the_band_and_service_days_use_the_same_origin() {
    let net = graph(include_bytes!("../fixtures/through_night.zip"));
    let mut q = request();
    q.query.limits.rides = 1;
    q.query.limits.extended_hours = true;
    q.query.date = 20260717;
    q.query.at_s = vec![86100];
    q.window_s = 420;
    assert_eq!(run(&net, &q)[0]["journey"]["status"], "unreachable");
    q.query.limits.adjacent_days = true;
    for width in [419, 420, 421] {
        q.window_s = width;
        let data = run(&net, &q);
        check_totals(&data);
        if width <= 420 {
            assert_eq!(data[0]["journey"]["status"], "unreachable");
        } else {
            let j = &data[0]["journey"];
            assert_eq!(j["waiting_s"], 210.5);
            assert_eq!(j["riding_s"], 1080.);
            let mut days = kind(&data, "segment")
                .iter()
                .map(|s| s["service_date"].as_u64().unwrap())
                .collect::<Vec<_>>();
            days.sort_unstable();
            assert_eq!(days, [20260717, 20260718]);
        }
    }
}

#[test]
fn reject_timetabled_detail_bad_windows_and_failed_sinks() {
    let net = graph(FEED);
    for field in ["capacity", "by_trip", "unknown"] {
        let mut q: Value = serde_json::from_str(EXAMPLE).unwrap();
        q[field] = json!(false);
        assert!(serde_json::from_value::<FrequencyAssignmentRequest>(q).is_err());
    }
    for i in 0..10 {
        let mut q = request();
        match i {
            0 => q.query.allow_estimates = false,
            1 => q.query.arrive_by = true,
            2 => q.query.mode = TravelMode::Walk,
            3 => q.window_s = 0,
            4 => q.window_s = u32::MAX,
            5 => q.window_s = 57601,
            6 => q.query.cell_budget = 0,
            7 => q.demand[0].passengers = f64::NAN,
            8 => q.demand[0].sample = 1,
            _ => q.query.limits.rides = 9,
        }
        assert!(
            net.assign_frequency(&q, |_| panic!("invalid request emitted a row"))
                .is_err()
        );
    }
    let mut q = request();
    let cancel = CancelToken::new();
    let mut calls = 0;
    let res = net.assign_frequency_with_cancel(&q, &cancel, |r| {
        calls += 1;
        assert!(matches!(r, FrequencyAssignmentRow::Pair(_)));
        cancel.cancel();
        Ok(())
    });
    assert!(res.is_err());
    assert_eq!(calls, 1);
    assert!(
        net.assign_frequency_with_cancel(&q, &cancel, |_| panic!("cancelled"))
            .is_err()
    );
    q.by_pair = false;
    assert_eq!(
        net.assign_frequency(&q, |_| Err("closed".into()))
            .unwrap_err(),
        "closed"
    );
    q.query.limits.max_snap_m = Some(0.);
    q.query.origins[0] = Coordinate::new(-77.05, 38.90001);
    let data = run(&net, &q);
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["unreachable"], 12.);
}
