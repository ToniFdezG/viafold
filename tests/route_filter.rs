//! Apply route restrictions to the search, including stay-seated segments.
use serde_json::{Value, json};
use viafold::kernel::{self as k, TripUpdate};
use viafold::{
    Engine, JourneyCell, JourneyMatrixRequest, Leg, Limits, MatrixRequest, RouteRequest,
};

const THROUGH: &[u8] = include_bytes!("fixtures/through.zip");

fn build(files: &[(&str, &[u8])]) -> Engine {
    let g = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        files,
        &Default::default(),
    )
    .unwrap();
    Engine::new(k::Network::from_bytes(&g.to_bytes()).unwrap()).unwrap()
}
fn query() -> RouteRequest {
    serde_json::from_value(json!({"date":20260715,"at_s":28500,
        "origin":[-77.05,38.9],"destination":[-77.03,38.91],
        "limits":{"walk_minutes":3,"rides":1,"trip_minutes":60}
    }))
    .unwrap()
}
fn restrict(filter: Value) -> Limits {
    serde_json::from_value(
        json!({"walk_minutes":3,"rides":1,"trip_minutes":60,"route_filter":filter}),
    )
    .unwrap()
}
fn line(feed: &str, id: &str) -> Value {
    json!({"feed":feed,"route":id})
}
fn only(feed: &str) -> Limits {
    restrict(json!({"include":[line(feed,"L:1"),line(feed,"L:2")]}))
}
fn check(net: &Engine, q: &RouteRequest, arrival: Option<u32>) {
    let route = net.route(q).unwrap();
    assert_eq!(route.as_ref().map(|j| j.arrival_s), arrival);
    let mut m:JourneyMatrixRequest=serde_json::from_value(json!({
        "date":q.date,"at_s":[q.at_s,q.at_s],"arrive_by":q.arrive_by,
        "allow_estimates":q.allow_estimates,"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]]
    })).unwrap();
    m.limits = q.limits.clone();
    let mut cells = Vec::new();
    net.journey_matrix(&m, |r| {
        cells.extend_from_slice(r.cells);
        Ok(())
    })
    .unwrap();
    assert_eq!(cells.len(), 2);
    for cell in cells {
        match (&route, cell) {
            (None, JourneyCell::Unreachable) => (),
            (
                Some(j),
                JourneyCell::Found {
                    arrival_s,
                    departure_s,
                    ..
                },
            ) => assert_eq!((j.arrival_s, j.departure_s), (arrival_s, departure_s)),
            _ => panic!("clock disagrees with route"),
        }
    }
    if q.arrive_by {
        return;
    }
    let mut sampled:MatrixRequest=serde_json::from_value(json!({
        "date":q.date,"departures_s":[q.at_s],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]]
    })).unwrap();
    sampled.limits = q.limits.clone();
    let mut minutes = Vec::new();
    net.matrix(&sampled, |r| {
        minutes.extend_from_slice(r.minutes);
        Ok(())
    })
    .unwrap();
    assert_eq!(minutes, [arrival.map(|a| (a - q.at_s) / 60)]);
}
#[test]
fn exclusion_applies_to_the_entire_through_service_in_both_directions() {
    let net = build(&[("blue.zip", THROUGH)]);
    let mut q = query();
    for back in [false, true] {
        q.arrive_by = back;
        q.at_s = if back { 30601 } else { 28500 };
        for id in ["L:1", "L:2"] {
            q.limits = only("blue");
            check(&net, &q, Some(30601));
            q.limits = restrict(json!({"exclude":[line("blue",id)]}));
            check(&net, &q, None);
            q.limits = restrict(json!({"include":[line("blue",id)]}));
            check(&net, &q, None);
        }
        q.limits = only("blue");
        q.limits.transit_modes = Some(vec!["BUS".into()]);
        check(&net, &q, None);
        q.limits = query().limits;
        check(&net, &q, Some(30601));
    }
}
#[test]
fn equal_ids_from_different_feeds_do_not_leak_across_concurrent_requests() {
    let net = build(&[("blue.zip", THROUGH), ("red.zip", THROUGH)]);
    let original = net.network().to_bytes();
    std::thread::scope(|s| {
        for (wanted, other) in [("blue", "red"), ("red", "blue")] {
            let net = &net;
            s.spawn(move || {
                let mut q = query();
                for by_name in [true, false, true, false] {
                    q.limits = if by_name {
                        only(wanted)
                    } else {
                        restrict(json!({"exclude":[line(other,"L:1")]}))
                    };
                    check(net, &q, Some(30601));
                    let choices = net.plan(&q, 3).unwrap();
                    assert!(!choices.is_empty());
                    for j in choices {
                        let ids: Vec<_> = j
                            .journey
                            .legs
                            .iter()
                            .filter_map(|l| match l {
                                Leg::Transit(t) => t.trip.as_ref().unwrap().feed.as_deref(),
                                _ => None,
                            })
                            .collect();
                        assert_eq!(ids, [wanted, wanted]);
                    }
                }
            });
        }
    });
    let mut q = query();
    q.limits = restrict(json!({"include":[line("blue","L:1"),line("red","L:2")]}));
    check(&net, &q, None);
    q.destination = q.origin;
    assert!(
        net.route(&q)
            .unwrap()
            .is_some_and(|j| j.journey.boardings == 0)
    );
    assert_eq!(net.network().to_bytes(), original);
}
#[test]
fn filters_follow_the_calendar_and_never_undo_a_cancellation() {
    let mut q = query();
    let night = build(&[("blue.zip", include_bytes!("fixtures/through_night.zip"))]);
    q.limits = only("blue");
    q.limits.adjacent_days = true;
    q.date = 20260717;
    q.at_s = 86100;
    check(&night, &q, Some(87601));
    q.limits = restrict(json!({"exclude":[line("blue","L:2")]}));
    q.limits.adjacent_days = true;
    check(&night, &q, None);
    let net = build(&[("blue.zip", THROUGH), ("red.zip", THROUGH)]);
    q = query();
    let update = TripUpdate {
        trip: "A:2".into(),
        cancelled: true,
        ..Default::default()
    };
    let rt = Engine::new(k::apply_trip_updates(net.network(), "blue", q.date, &[update]).unwrap())
        .unwrap();
    q.limits = only("blue");
    check(&rt, &q, None);
    check(&net, &q, Some(30601));
    q.limits = only("red");
    check(&rt, &q, Some(30601));
}
#[test]
fn invalid_scopes_are_errors_even_before_endpoint_projection() {
    let net = build(&[("blue.zip", THROUGH)]);
    let mut q = query();
    q.origin = viafold::Coordinate::new(0., 0.);
    let r = line("blue", "L:1");
    for bad in [
        json!({"include":[]}),
        json!({"exclude":[r,r]}),
        json!({"include":[line("red","L:1")]}),
        json!({"exclude":[line("blue","1")]}),
        json!({"include":[r,line("blue","")]}),
        json!({"include":[line("","L:1")]}),
        json!({"include":(0..257).map(|i|line("blue",&i.to_string())).collect::<Vec<_>>()}),
    ] {
        q.limits = restrict(bad);
        assert!(net.route(&q).unwrap_err().contains("route"));
    }
    for bad in [
        json!({"include":[r],"exclude":[r]}),
        json!({"include":[{"route":"L:1"}]}),
        json!({"exclude":[{"feed":"blue","route":"L:1","id":"L:2"}]}),
    ] {
        assert!(serde_json::from_value::<Limits>(json!({"route_filter":bad})).is_err());
    }
    q.limits = only("blue");
    q.mode = viafold::TravelMode::Walk;
    assert!(net.route(&q).unwrap_err().contains("route_filter"));
}

#[test]
fn excluding_the_earliest_branch_finds_a_later_feasible_trip() {
    let net = build(&[("blue.zip", include_bytes!("fixtures/split.zip"))]);
    let mut q = query();
    check(&net, &q, Some(30601));
    q.limits = restrict(json!({"exclude":[line("blue","L:3")]}));
    check(&net, &q, Some(31201));
    q.at_s = 31201;
    q.arrive_by = true;
    check(&net, &q, Some(31201));
    q.at_s -= 1;
    check(&net, &q, None);
}
#[test]
fn restricting_frequencies_preserves_the_draws_of_the_retained_line() {
    let net = build(&[("line.zip", include_bytes!("fixtures/headways.zip"))]);
    let mut q: MatrixRequest = serde_json::from_value(json!({
        "date":20260715,"departures_s":[28500,28560],
        "origins":[[-77.05,38.9],[-77.05,38.9]],"destinations":[[-77.04,38.905],[-77.03,38.91]],
        "sampling":{"window_minutes":10,"draws_per_minute":6,"percentiles":[10,50,90]},
        "limits":{"walk_minutes":3,"rides":2,"trip_minutes":60}
    }))
    .unwrap();
    let run = |q: &MatrixRequest| {
        let mut rows = Vec::new();
        net.matrix(q, |r| {
            rows.push(r.minutes.to_vec());
            Ok(())
        })
        .unwrap();
        rows
    };
    let both = run(&q);
    assert!(both.iter().any(|r| r[1].is_some()));
    q.limits.route_filter = restrict(json!({"include":[line("line","R1")]})).route_filter;
    q.cell_budget = 6;
    q.limits.threads = 2;
    let first = run(&q);
    assert_eq!(first.len(), both.len());
    for (a, b) in both.iter().zip(first) {
        assert!(a[0].is_some());
        assert_eq!(b, [a[0], None]);
    }
    q.limits.route_filter =
        restrict(json!({"include":[line("line","R1"),line("line","R2")]})).route_filter;
    assert_eq!(both, run(&q));
}
