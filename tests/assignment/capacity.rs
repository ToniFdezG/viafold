//! Independent capacity checks using ordinary run loads as the reference.
use super::*;
use viafold::VehicleCapacity;

fn policy(v: Value) -> Option<VehicleCapacity> {
    Some(serde_json::from_value(v).unwrap())
}

fn uniform(n: f64) -> Option<VehicleCapacity> {
    Some(VehicleCapacity {
        default: Some(n),
        rules: Vec::new(),
    })
}

fn without_capacity(mut data: Vec<Value>) -> Vec<Value> {
    for row in &mut data {
        let map = row.as_object_mut().unwrap();
        map.remove("crowding");
        map.remove("occupancy");
    }
    data
}

#[test]
fn most_specific_rule_wins_in_any_order_and_never_reroutes_demand() {
    let net = graph(LINE);
    let mut q = groups();
    let baseline = rows(&net, &q);
    assert!(
        baseline
            .iter()
            .all(|r| r.get("crowding").is_none() && r.get("occupancy").is_none())
    );
    let mut rules = vec![
        json!({"kind":"mode","mode":"BUS","capacity":22}),
        json!({"kind":"route","feed":"line","route":"R1","capacity":19}),
        json!({"kind":"route","feed":"line","route":"R1","direction":0,"capacity":14.25}),
        json!({"kind":"trip","feed":"line","trip":"T1","capacity":12}),
    ];
    for expected in [12., 14.25, 19., 22., 30.] {
        q.capacity = policy(json!({"default":30,"rules":rules}));
        let data = rows(&net, &q);
        assert_eq!(without_capacity(data.clone()), baseline);
        let runs = kind(&data, "trip");
        let first = &runs[0]["occupancy"];
        assert_eq!(first["capacity"], expected);
        assert_eq!(first["excess"], (14.25_f64 - expected).max(0.));
        near(first["load_factor"].as_f64().unwrap(), 14.25 / expected);
        let second = if rules.is_empty() { 30. } else { 22. };
        assert_eq!(runs[1]["occupancy"]["capacity"], second);
        let total = &data.last().unwrap()["crowding"];
        assert_eq!(total["assessed"], 2);
        assert_eq!(total["over_capacity"], u32::from(expected < 14.25));
        near(
            total["peak_load_factor"].as_f64().unwrap(),
            (14.25 / expected).max(17. / second),
        );
        rules.reverse();
        q.capacity = policy(json!({"default":30,"rules":rules}));
        assert_eq!(rows(&net, &q), data);
        rules.reverse();
        rules.pop();
    }
}

#[test]
fn scoped_keys_and_missing_values_survive_batches_and_summary_only_output() {
    let net = build(&[("a.zip", LINE), ("b.zip", LINE)]);
    let mut q = request();
    q.query.limits.walk_minutes = 5;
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
    q.demand = vec![demand(0, 0, 0, 1.25); 16];
    q.capacity = policy(json!({"rules":[
        {"kind":"trip","feed":"b","trip":"T1","capacity":1},
        {"kind":"route","feed":"a","route":"R2","capacity":1},
        {"kind":"route","feed":"b","route":"R2","direction":1,"capacity":1},
        {"kind":"route","feed":"a","route":"R1","capacity":8}
    ]}));
    let all = rows(&net, &q);
    let runs = kind(&all, "trip");
    assert_eq!(
        runs[0]["occupancy"],
        json!({"capacity":8.,"load_factor":2.5,"excess":12.})
    );
    assert_eq!(
        runs[1]["occupancy"],
        json!({"capacity":null,"load_factor":null,"excess":null})
    );
    let total = &all.last().unwrap()["crowding"];
    assert_eq!(
        *total,
        json!({"assessed":1,"over_capacity":1,"pooled":0,"missing_capacity":1,"peak_load_factor":2.5})
    );
    let lines = kind(&all, "route");
    assert_eq!(lines[0]["crowding"]["over_capacity"], 1);
    assert_eq!(lines[1]["crowding"]["peak_load_factor"], Value::Null);
    q.query.cell_budget = 1;
    q.query.limits.threads = 3;
    q.by_trip = false;
    assert_eq!(
        rows(&net, &q),
        all.into_iter()
            .filter(|r| r["kind"] != "trip")
            .collect::<Vec<_>>()
    );
}

#[test]
fn separate_exact_departures_but_never_divide_pooled_headway_load_by_one_vehicle() {
    let mut q = request();
    q.demand = vec![demand(0, 1, 0, 3.), demand(0, 1, 1, 8.)];
    q.capacity = uniform(8.);
    let net = graph(include_bytes!("../fixtures/exact_frequency.zip"));
    let data = rows(&net, &q);
    let runs = kind(&data, "trip");
    assert_eq!(runs[0]["occupancy"]["load_factor"], 0.375);
    assert_eq!(runs[1]["occupancy"]["load_factor"], 1.);
    assert_eq!(kind(&data, "segment")[0]["load"], 11.);
    assert_eq!(
        data.last().unwrap()["crowding"],
        json!({"assessed":2,"over_capacity":0,"pooled":0,"missing_capacity":0,"peak_load_factor":1.})
    );

    let net = graph(include_bytes!("../fixtures/headway_dwell.zip"));
    let strict = rows(&net, &q);
    assert_eq!(strict.last().unwrap()["crowding"]["assessed"], 0);
    assert_eq!(strict.last().unwrap()["crowding"]["pooled"], 0);
    q.query.allow_estimates = true;
    let data = rows(&net, &q);
    let runs = kind(&data, "trip");
    assert_eq!(runs[0]["load"], 11.);
    assert_eq!(
        runs[0]["occupancy"],
        json!({"capacity":8.,"load_factor":null,"excess":null})
    );
    assert_eq!(
        data.last().unwrap()["crowding"],
        json!({"assessed":0,"over_capacity":0,"pooled":1,"missing_capacity":0,"peak_load_factor":null})
    );
}

#[test]
fn linked_runs_and_loops_count_occupied_segments_even_without_direction() {
    let net = graph(include_bytes!("../fixtures/through_night.zip"));
    let mut q = request();
    q.query.date = 20260717;
    q.query.at_s = vec![86100];
    q.query.limits.adjacent_days = true;
    q.capacity = policy(json!({"rules":[
        {"kind":"route","feed":"line","route":"L:1","direction":0,"capacity":1},
        {"kind":"route","feed":"line","route":"L:1","capacity":25},
        {"kind":"trip","feed":"line","trip":"B:1","capacity":10}
    ]}));
    let data = rows(&net, &q);
    let trips = kind(&data, "trip");
    assert_eq!(trips.len(), 2);
    for row in trips {
        let expected = if row["route"] == "L:1" { 0.5 } else { 1.25 };
        assert_eq!(row["occupancy"]["load_factor"], expected);
    }
    assert_eq!(data.last().unwrap()["boardings"], 12.5);
    assert_eq!(data.last().unwrap()["crowding"]["over_capacity"], 1);

    let net = graph(include_bytes!("../fixtures/loop.zip"));
    let mut q = request();
    q.capacity = uniform(10.);
    q.demand.push(demand(0, 0, 1, 4.));
    let runs = rows(&net, &q);
    let n = kind(&runs, "trip").len();
    assert_eq!(n, 3);
    q.by_trip = false;
    let data = rows(&net, &q);
    assert_eq!(data.last().unwrap()["crowding"]["assessed"], n);
    assert_eq!(data.last().unwrap()["crowding"]["over_capacity"], n);
    assert_eq!(data.last().unwrap()["crowding"]["peak_load_factor"], 1.65);
}

#[test]
fn invalid_policies_fail_before_output_and_do_not_echo_keys() {
    let net = graph(LINE);
    let mut q = groups();
    let mode = json!({"kind":"mode","mode":"BUS","capacity":10});
    let route = json!({"kind":"route","feed":"line","route":"R1","capacity":1});
    let trip = json!({"kind":"trip","feed":"line","trip":"T1","capacity":2});
    for bad in [
        json!({}),
        json!({"rules":[]}),
        json!({"default":0}),
        json!({"rules":[mode,mode]}),
        json!({"rules":[route,route]}),
        json!({"rules":[trip,trip]}),
        json!({"rules":[{"kind":"route","feed":"line","route":"R1","direction":2,"capacity":1}]}),
        json!({"rules":[{"kind":"route","feed":"line","route":"private","capacity":1}]}),
        json!({"rules":[{"kind":"route","feed":"private","route":"R1","capacity":1}]}),
        json!({"rules":[{"kind":"mode","mode":"private","capacity":1}]}),
        json!({"rules":[{"kind":"trip","feed":"line","trip":"private","capacity":1}]}),
        json!({"rules":[{"kind":"trip","feed":"line","trip":"","capacity":1}]}),
        json!({"rules":[{"kind":"trip","feed":"line","trip":"T1","capacity":-1}]}),
        json!({"rules":vec![mode;4097]}),
    ] {
        q.capacity = policy(bad);
        let err = net.assign(&q, |_| panic!("unexpected output")).unwrap_err();
        assert!(!err.contains("private"));
    }
    for n in [f64::NAN, f64::INFINITY, -1.] {
        q.capacity = uniform(n);
        net.assign(&q, |_| panic!()).unwrap_err();
    }
    for bad in [
        json!({"typo":1}),
        json!({"rules":[{"kind":"mode","mode":"BUS","capacity":2,"typo":true}]}),
    ] {
        assert!(serde_json::from_value::<VehicleCapacity>(bad).is_err());
    }
    q.capacity = uniform(f64::MIN_POSITIVE);
    let err = net
        .assign(&q, |r| {
            assert!(!matches!(r, AssignmentRow::Summary(_)));
            Ok(())
        })
        .unwrap_err();
    assert!(err.contains("numeric"));
    q.capacity = uniform(5.);
    q.by_pair = false;
    q.by_trip = false;
    let token = CancelToken::new();
    let mut count = 0;
    net.assign_with_cancel(&q, &token, |_| {
        count += 1;
        token.cancel();
        Ok(())
    })
    .unwrap_err();
    assert_eq!(count, 1);
    assert_eq!(
        rows(&net, &q).last().unwrap()["crowding"]["over_capacity"],
        2
    );
}
