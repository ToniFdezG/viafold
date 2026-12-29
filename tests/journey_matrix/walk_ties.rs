//! Walking is a final tie-break, even when a shorter walk leads to
//! boarding later at another call of the same vehicle.
use super::{network, query, run, verify};
use viafold::{JourneyCell, RouteRequest, TravelMode};

fn request() -> RouteRequest {
    serde_json::from_str(
        r#"{
        "origin":[-77.04,38.905],"destination":[-77.03,38.91],
        "date":20260715,"at_s":27000,
        "policy":{"board_slack_s":0,"transfer_slack_s":0,"direct_walk_s":0},
        "limits":{"walk_minutes":30,"trip_minutes":90,"rides":3}
    }"#,
    )
    .unwrap()
}

#[test]
fn less_walking_can_mean_more_waiting_for_the_same_arrival() {
    let net = network(include_bytes!("../fixtures/loop.zip"));
    let mut q = request();
    let default = net.route(&q).unwrap().unwrap();
    let options = net.plan(&q, 8).unwrap();
    assert!(!q.policy.prefer_less_walking);
    q.policy.prefer_less_walking = true;
    let preferred = net.route(&q).unwrap().unwrap();
    for c in [&default, &preferred] {
        assert_eq!(
            (c.departure_s, c.arrival_s, c.journey.boardings),
            (27_000, 30_001, 1)
        );
        assert!(!c.estimated);
        assert_eq!(c.journey.duration_seconds, 3001);
    }
    let times = |c: &viafold::Candidate| {
        let j = &c.journey;
        (
            j.walking_seconds.unwrap(),
            j.waiting_seconds.unwrap(),
            j.riding_seconds.unwrap(),
        )
    };
    assert_eq!(times(&default), (1426, 375, 1200));
    assert_eq!(times(&preferred), (2, 2039, 960));
    assert_eq!(times(&preferred), times(&options[0]));
    assert_eq!(net.plan(&q, 8).unwrap()[0].journey, options[0].journey);
    q.policy.prefer_less_walking = false;
    assert_eq!(net.route(&q).unwrap().unwrap().journey, default.journey);
    q.policy.prefer_less_walking = true;
    q.mode = TravelMode::Walk;
    assert!(net.route(&q).unwrap_err().contains("prefer_less_walking"));
}

#[test]
fn shared_departures_and_deadlines_use_the_same_walking_tie_break() {
    let net = network(include_bytes!("../fixtures/loop.zip"));
    let r = request();
    let mut q = query();
    q.policy = r.policy;
    q.policy.prefer_less_walking = true;
    q.limits = r.limits;
    q.limits.threads = 2;
    q.origins = vec![
        r.origin,
        viafold::Coordinate::new(-77.05, 38.9),
        viafold::Coordinate::new(-77.041, 38.905),
        viafold::Coordinate::new(-77.047, 38.903),
    ];
    q.destinations = vec![
        r.destination,
        viafold::Coordinate::new(-77.05, 38.9),
        viafold::Coordinate::new(-77.031, 38.91),
        viafold::Coordinate::new(-77.03, 38.909),
    ];
    for reverse in [false, true] {
        q.arrive_by = reverse;
        q.at_s = if reverse {
            vec![30_000, 30_001, 30_002]
        } else {
            vec![27_000, 27_374, 27_375, 27_376]
        };
        q.cell_budget = 4096;
        let shared = run(&net, &q);
        verify(&net, &q);
        q.cell_budget = q.destinations.len() * q.at_s.len();
        assert_eq!(shared, run(&net, &q));
        if reverse {
            assert_eq!(shared[0][0], JourneyCell::Unreachable);
        }
        let from = if reverse { 29_039 } else { 27_000 };
        assert_eq!(
            shared[usize::from(reverse)][0],
            JourneyCell::Found {
                departure_s: from,
                arrival_s: 30_001,
                duration_s: 30_001 - from,
                walking_s: 2,
                boardings: 1,
                estimated: false,
            }
        );
    }
}

#[test]
fn a_direct_walk_wins_against_one_ride_only_until_the_clock_tie() {
    let net = network(include_bytes!("../fixtures/fixture.zip"));
    let mut q = request();
    q.destination = q.origin;
    q.origin = viafold::Coordinate::new(-77.05, 38.9);
    q.policy.direct_walk_s = None;
    q.policy.prefer_less_walking = true;
    // At 27,977 both options arrive at 29,401. Both have zero
    // transfers, but only the direct walk has zero boardings.
    for (at, arrival, boards, walk) in [
        (27_976, 29_400, 0, 1424),
        (27_977, 29_401, 0, 1424),
        (27_978, 29_401, 1, 2),
    ] {
        q.at_s = at;
        let trip = net.route(&q).unwrap().unwrap();
        assert_eq!(trip.arrival_s, arrival);
        assert_eq!(trip.journey.boardings, boards);
        assert_eq!(trip.journey.walking_seconds, Some(walk));
    }
}
