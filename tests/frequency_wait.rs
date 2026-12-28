//! Hand-calculated waits on a half-open interval and a scheduled frequency.
use serde_json::json;
use viafold::{Engine, JourneyCell, JourneyMatrixRequest, Leg, RouteRequest, kernel};

fn network(bytes: &[u8]) -> Engine {
    Engine::new(
        kernel::build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("service.zip", bytes)],
            &kernel::BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap()
}

fn request(wait: &str, at: u32) -> RouteRequest {
    serde_json::from_value(json!({
        "date": 20260715, "at_s": at,
        "origin": [-77.05, 38.9], "destination": [-77.04, 38.905],
        "limits": {"walk_minutes":5, "trip_minutes":60, "rides":2},
        "allow_estimates": true, "policy": {"frequency_wait":wait, "board_slack_s":0}
    }))
    .unwrap()
}

#[test]
fn full_headway_includes_slack_and_keeps_the_period_half_open() {
    // First stop departure 08:00. Dwell starts two minutes earlier.
    // Access and egress each cost one second. The ride takes 600 seconds.
    let net = network(include_bytes!("fixtures/headway_dwell.zip"));
    for (at, slack, expected_board) in [
        (28_000, 0, Some(28_800)), // enough time before the period opens
        (28_499, 0, Some(28_800)),
        (28_500, 0, Some(28_801)),
        (28_800, 0, Some(29_101)),
        (28_800, 61, Some(29_162)),
        (29_098, 0, Some(29_399)), // last possible second
        (29_099, 0, None),
        (29_100, 0, None),
    ] {
        let mut q = request("full_headway", at);
        q.policy.board_slack_s = slack;
        let trip = net.route(&q).unwrap();
        assert_eq!(
            trip.as_ref().map(|t| t.arrival_s),
            expected_board.map(|b| b + 601)
        );
        if let Some(c) = trip {
            assert!(c.estimated);
            let leg = c
                .journey
                .legs
                .iter()
                .find_map(|l| match l {
                    Leg::Transit(t) => Some(t),
                    _ => None,
                })
                .unwrap();
            assert!(leg.quality.expected_wait);
            assert_eq!(
                serde_json::to_value(&leg.quality).unwrap()["frequency_wait"],
                "full_headway"
            );
            assert_eq!(net.plan(&q, 4).unwrap()[0].arrival_s, c.arrival_s);
        }
    }
}

#[test]
fn wait_policy_is_per_query_and_the_deadline_inverts_forward_boarding() {
    let net = network(include_bytes!("fixtures/headways.zip"));
    for (wait, arrival) in [
        ("half_headway", 29_552),
        ("full_headway", 29_702),
        ("half_headway", 29_552),
    ] {
        let mut q = request(wait, 28_800);
        assert_eq!(net.route(&q).unwrap().unwrap().arrival_s, arrival);
        for back in [false, true] {
            q.arrive_by = back;
            q.at_s = if back { arrival } else { 28_800 };
            let trip = net.route(&q).unwrap().unwrap();
            assert_eq!((trip.departure_s, trip.arrival_s), (28_800, arrival));
            let matrix = JourneyMatrixRequest {
                mode: q.mode,
                date: q.date,
                arrive_by: back,
                at_s: vec![q.at_s, q.at_s - 1, q.at_s],
                origins: vec![q.origin],
                destinations: vec![q.destination, q.destination],
                limits: q.limits.clone(),
                cell_budget: 6,
                allow_estimates: true,
                policy: q.policy.clone(),
            };
            let mut cells = 0;
            net.journey_matrix(&matrix, |row| {
                let shift = u32::from(row.sample == 1);
                for cell in row.cells {
                    let JourneyCell::Found {
                        departure_s,
                        arrival_s,
                        estimated: true,
                        ..
                    } = *cell
                    else {
                        panic!("missing estimated trip")
                    };
                    assert_eq!((departure_s, arrival_s), (28_800 - shift, arrival - shift));
                    cells += 1;
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(cells, 6);
        }
        q.allow_estimates = false;
        assert!(net.route(&q).unwrap_err().contains("estimated"));
    }
}

#[test]
fn scheduled_frequency_never_charges_an_extra_wait() {
    let net = network(include_bytes!("fixtures/exact_frequency.zip"));
    for wait in ["half_headway", "full_headway"] {
        let mut q = request(wait, 28_799);
        q.allow_estimates = false;
        for (at, arrival) in [(28_799, 29_401), (28_800, 29_701)] {
            q.at_s = at;
            let trip = net.route(&q).unwrap().unwrap();
            assert_eq!(trip.arrival_s, arrival);
            assert!(!trip.estimated);
            for leg in &trip.journey.legs {
                if let Leg::Transit(t) = leg {
                    assert!(!t.quality.expected_wait);
                    assert!(
                        serde_json::to_value(&t.quality)
                            .unwrap()
                            .get("frequency_wait")
                            .is_none()
                    );
                }
            }
        }
        q.at_s = 29_100;
        assert!(net.route(&q).unwrap().is_none());
    }
}

#[test]
fn illustrated_request_uses_the_headway_feed() {
    let source = include_str!("../docs/computations.md");
    let (_, block) = source.split_once("```json\n").expect("frequency example");
    let (body, _) = block.split_once("```").expect("closed JSON block");
    let mut value: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(
        value.as_object_mut().unwrap().remove("op"),
        Some(json!("route"))
    );
    let q: RouteRequest = serde_json::from_value(value).unwrap();
    let engine = network(include_bytes!("fixtures/headway_dwell.zip"));
    let candidate = engine.route(&q).unwrap().unwrap();
    assert_eq!(candidate.arrival_s, 29_702);
    assert!(candidate.estimated);
}
