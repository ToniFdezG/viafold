//! Public siting studies use the same clocks, missing pairs and estimates as a single trip.
use serde_json::{Value, json};
use viafold::kernel::{self as k, TripUpdate};
use viafold::{CancelToken, CatchmentRequest, Engine, FacilityRequest};

fn engine() -> Engine {
    Engine::new(
        k::build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("line.zip", include_bytes!("fixtures/fixture.zip"))],
            &Default::default(),
        )
        .unwrap(),
    )
    .unwrap()
}
fn query(detailed: bool) -> Value {
    let mut q = json!({"date":20260715,"origins":[[-77.05,38.9],[0.,0.]],"destinations":[[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2},"cell_budget":1});
    if detailed {
        q["op"] = json!("journey_matrix");
        q["at_s"] = json!([28500]);
    } else {
        q["op"] = json!("matrix");
        q["departures_s"] = json!([28500]);
    }
    q
}
fn study(q: Value, model: Value) -> FacilityRequest {
    serde_json::from_value(json!({"query":q,"model":model,"demand":[5.,7.]})).unwrap()
}
fn cover(q: Value, cutoff: u32) -> FacilityRequest {
    study(
        q,
        json!({"kind":"max_cover","count":1,"cutoff_s":cutoff,"exact_node_limit":8}),
    )
}

#[test]
fn keep_the_last_second_of_a_trip_and_its_resolution() {
    let e = engine();
    let sampled = e.facilities(&cover(query(false), 2100)).unwrap();
    assert_eq!(
        (sampled.covered, sampled.costs.resolution_s),
        (Some(5.), 60)
    );
    assert_eq!(sampled.costs.estimated, None);
    assert_eq!(sampled.costs.network_has_frequencies, Some(false));
    for (time, expected) in [(2100, 0.), (2101, 5.), (2102, 5.)] {
        let plan = e.facilities(&cover(query(true), time)).unwrap();
        assert_eq!(plan.covered, Some(expected));
        assert_eq!(plan.upper_bound, plan.covered);
        assert!(plan.exact_nodes.is_some());
        assert_eq!(
            (plan.costs.resolution_s, plan.costs.estimated),
            (1, Some(0))
        );
        assert_eq!((plan.costs.reachable, plan.costs.missing), (1, 1));
        assert_eq!(plan.total_demand, 12.);
        if expected > 0. {
            assert_eq!(plan.nearest_s, [Some(2101), None]);
            assert_eq!(plan.unservable, [1]);
        }
    }
    let mut reverse = query(true);
    reverse["arrive_by"] = json!(true);
    reverse["at_s"] = json!([30601]);
    let plan = e.facilities(&cover(reverse.clone(), 1863)).unwrap();
    assert_eq!(plan.nearest_s, [Some(1863), None]);
    assert_eq!(
        e.facilities(&cover(reverse, 1862)).unwrap().covered,
        Some(0.)
    );
}

#[test]
fn honor_fixed_sites_travel_models_and_capacity() {
    let net = engine();
    let mut q = query(false);
    q["destinations"] = json!([[-77.03, 38.91], [-77.04, 38.905]]);
    q["cell_budget"] = json!(2);
    for kind in ["p_center", "p_median"] {
        let r = net
            .facilities(&study(q.clone(), json!({"kind":kind,"count":1})))
            .unwrap();
        assert_eq!(r.model, kind);
        assert_eq!(r.nearest, [Some(1), None]);
        assert_eq!(r.objective, if kind == "p_center" { 15. } else { 75. });
        assert_eq!(r.covered, None);
    }
    let mut set = study(
        q.clone(),
        json!({"kind":"set_cover","share":0.4,"cutoff_s":2100}),
    );
    set.existing = vec![0];
    let baseline = net.facilities(&set).unwrap();
    assert!(baseline.sites.is_empty());
    assert_eq!(baseline.covered_before, Some(5.));
    let limited = net
        .facilities(&study(
            q.clone(),
            json!({"kind":"max_cover","count":3,"capacity":[1.,2.],"cutoff_s":1500}),
        ))
        .unwrap();
    assert_eq!(limited.sites, [1, 1, 1]);
    assert_eq!(limited.served, [5., 0.]);
    assert_eq!(limited.flows, [(0, 1, 5.)]);
    assert_eq!(limited.exact_nodes, None);
    // Compare one and several routing chunks across worker counts.
    q["cell_budget"] = json!(4);
    q["limits"]["threads"] = json!(2);
    let same = net
        .facilities(&study(
            q,
            json!({"kind":"max_cover","count":3,"capacity":[1.,2.],"cutoff_s":1500}),
        ))
        .unwrap();
    assert_eq!(
        serde_json::to_value(same).unwrap(),
        serde_json::to_value(limited).unwrap()
    );
}

#[test]
fn strict_rejection_is_distinct_from_unreachable_supply() {
    let base = engine();
    let e = Engine::new(
        k::apply_trip_updates(
            base.network(),
            "line",
            20260715,
            &[TripUpdate {
                trip: "T2".into(),
                delay_s: Some(60),
                ..Default::default()
            }],
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        e.facilities(&cover(query(true), 2400))
            .unwrap_err()
            .contains("estimated")
    );
    let mut q = query(true);
    q["allow_estimates"] = json!(true);
    let plan = e.facilities(&cover(q, 2400)).unwrap();
    assert_eq!(plan.costs.estimated, Some(1));
    assert_eq!(plan.nearest_s, [Some(2161), None]);
    assert_eq!(
        base.facilities(&cover(query(true), 2400))
            .unwrap()
            .costs
            .estimated,
        Some(0)
    );
}

#[test]
fn catchment_reuses_the_routing_clock_and_counts_unused_supply() {
    let e = engine();
    let mut study: CatchmentRequest = serde_json::from_value(
        json!({"query":query(true),"demand":[5.,10.],"supply":[15.],"cutoff_s":2100}),
    )
    .unwrap();
    let short = e.catchment(&study).unwrap();
    assert_eq!(short.unreached_supply, 15.);
    assert_eq!(short.index, [0., 0.]);
    study.cutoff_s = 2101;
    let result = e.catchment(&study).unwrap();
    assert_eq!(result.index, [3., 0.]);
    assert_eq!(result.ratio, [3.]);
    assert_eq!(result.catchment_demand, [5.]);
    study.cutoff_s = 0;
    assert!(e.catchment(&study).is_err());
    study.decay = viafold::Decay::FixedExponential { rate: 0.001 };
    assert!((e.catchment(&study).unwrap().index[0] - 3.).abs() < 1e-10);
    study.supply.clear();
    assert!(e.catchment(&study).is_err());
    let token = CancelToken::new();
    token.cancel();
    assert!(
        e.catchment_with_cancel(&study, &token)
            .unwrap_err()
            .contains("cancel")
    );
}

#[test]
fn reject_ambiguous_slices_or_malformed_models_before_selecting_sites() {
    let e = engine();
    let mut bad = query(true);
    bad["at_s"] = json!([28500, 28501]);
    assert!(e.facilities(&cover(bad, 300)).is_err());
    let mut bad = query(false);
    bad["sampling"] = json!({"percentiles":[10,90]});
    assert!(e.facilities(&cover(bad, 300)).is_err());
    let mut study_bad = cover(query(true), 300);
    study_bad.existing = vec![0, 0];
    assert!(e.facilities(&study_bad).is_err());
    study_bad.existing.clear();
    study_bad.demand[1] = -0.5;
    assert!(e.facilities(&study_bad).is_err());
    for model in [
        json!({"kind":"max_cover","count":0,"cutoff_s":123}),
        json!({"kind":"max_cover","count":1,"capacity":[1.],"cutoff_s":123,"exact_node_limit":10}),
        json!({"kind":"max_cover","count":1,"capacity":[0.],"cutoff_s":123}),
        json!({"kind":"set_cover","share":0.0,"cutoff_s":299}),
    ] {
        assert!(e.facilities(&study(query(false), model)).is_err());
    }
    assert!(serde_json::from_value::<FacilityRequest>(json!({"query":query(false),"demand":[1.,2.],"model":{"kind":"p_median","count":1,"cutoff_s":30}})).is_err());
    let token = CancelToken::new();
    token.cancel();
    assert!(
        e.facilities_with_cancel(&cover(query(true), 2101), &token)
            .unwrap_err()
            .contains("cancel")
    );
}
