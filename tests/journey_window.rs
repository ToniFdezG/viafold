//! A window samples a single route query at several exact service clocks.
//! Independent point queries check both clocks, rejection status and geometry.
use viafold::kernel::{self, BuildOptions};
use viafold::{
    CancelToken, Coordinate, Engine, JourneyWindowRequest, JourneyWindowResult, Leg, TravelMode,
    WindowSample,
};

const A: Coordinate = Coordinate::new(-77.05, 38.9);
const H: Coordinate = Coordinate::new(-77.04, 38.905);
const B: Coordinate = Coordinate::new(-77.03, 38.91);
const FOUND: WindowSample = WindowSample::Found { rank: 1 };

fn network(feed: &[u8]) -> Engine {
    let net = kernel::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("line.zip", feed)],
        &BuildOptions::default(),
    )
    .unwrap();
    Engine::new(kernel::Network::from_bytes(&net.to_bytes()).unwrap()).unwrap()
}

fn request() -> JourneyWindowRequest {
    serde_json::from_str(
        r#"{
        "query":{"origin":[-77.05,38.9],"destination":[-77.03,38.91],"date":20260715,
        "at_s":28737,"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}},
        "through_s":28739,"step_s":1,"max_results":3
    }"#,
    )
    .unwrap()
}

fn check(net: &Engine, q: &JourneyWindowRequest) -> JourneyWindowResult {
    let w = net.journey_window(q).unwrap();
    assert_eq!(w.from_s, q.query.at_s);
    assert_eq!(w.through_s, q.through_s);
    assert_eq!(w.step_s, q.step_s);
    assert_eq!(w.max_results, q.max_results);
    assert_eq!(w.arrive_by, q.query.arrive_by);
    assert_eq!(w.choices.len(), w.distinct.min(w.max_results));
    assert_eq!(w.truncated, w.distinct > w.max_results);
    let clocks = (q.query.at_s..=q.through_s)
        .step_by(q.step_s as usize)
        .collect::<Vec<_>>();
    assert_eq!(w.samples.len(), clocks.len());
    let mut r = q.query.clone();
    for (sample, &at) in w.samples.iter().zip(&clocks) {
        r.at_s = at;
        match (sample, net.route(&r)) {
            (WindowSample::Found { rank }, Ok(Some(c))) => {
                assert!((1..=w.distinct).contains(rank));
                if let Some(choice) = w.choices.get(rank - 1) {
                    let selected = &choice.candidate;
                    if at == choice.at_s {
                        assert_eq!(
                            serde_json::to_value(&c).unwrap(),
                            serde_json::to_value(selected).unwrap()
                        );
                    }
                    assert_eq!(c.journey.boardings, selected.journey.boardings);
                }
            }
            (WindowSample::EstimatesRequired, Err(e)) if e.contains("only estimated") => {}
            (WindowSample::Unreachable, Ok(None)) => {}
            (row, actual) => panic!("wrong status at {at}: {row:?} {actual:?}"),
        }
    }
    for (i, c) in w.choices.iter().enumerate() {
        let at = clocks.iter().position(|&s| s == c.at_s).unwrap();
        assert_eq!(w.samples[at], WindowSample::Found { rank: i + 1 });
        r.arrive_by = false;
        r.at_s = c.candidate.departure_s;
        let replay = net.route(&r).unwrap().unwrap();
        assert_eq!(replay.journey, c.candidate.journey);
        if w.arrive_by {
            r.at_s += 1;
            let late = net.route(&r).unwrap();
            assert!(late.is_none_or(|t| t.arrival_s > c.at_s));
        }
    }
    w
}

#[test]
fn one_vehicle_chain_keeps_its_latest_sample_for_the_same_arrival() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = request();
    let w = check(&net, &q);
    assert_eq!(w.samples, [FOUND, FOUND, WindowSample::Unreachable]);
    assert_eq!(w.distinct, 1);
    assert_eq!(w.choices[0].at_s, 28_738);
    q.query.arrive_by = true;
    q.query.at_s = 30_600;
    q.through_s = 30_602;
    let w = check(&net, &q);
    assert_eq!(w.samples, [WindowSample::Unreachable, FOUND, FOUND]);
    assert_eq!(w.choices[0].at_s, 30_601);
    assert_eq!(w.choices[0].candidate.departure_s, 28_738);
}

#[test]
fn scheduled_instances_are_distinct_and_the_last_step_stays_inside() {
    let net = network(include_bytes!("fixtures/dense_frequency.zip"));
    let mut q = request();
    q.query.destination = H;
    q.query.policy.board_slack_s = 0;
    q.query.at_s = 28_800;
    q.through_s = 28_807;
    q.step_s = 2;
    q.max_results = 2;
    for reverse in [false, true] {
        q.query.arrive_by = reverse;
        let w = check(&net, &q);
        assert!(w.truncated);
        assert_eq!(w.distinct, 4);
        let rank = |i| WindowSample::Found { rank: i };
        let mut expected = [rank(1), rank(2), rank(3), rank(4)];
        if reverse {
            expected.reverse();
        }
        assert_eq!(w.samples, expected);
        assert_eq!(w.choices[0].at_s, if reverse { 28_806 } else { 28_800 });
        assert_ne!(
            w.choices[0].candidate.departure_s,
            w.choices[1].candidate.departure_s
        );
    }
}

#[test]
fn a_headway_estimate_cannot_identify_distinct_vehicles() {
    let net = network(include_bytes!("fixtures/headway_dwell.zip"));
    let mut q = request();
    q.query.destination = H;
    q.query.policy.board_slack_s = 0;
    q.query.at_s = 28_800;
    q.through_s = 28_803;
    let refused = check(&net, &q);
    assert_eq!(refused.distinct, 0);
    assert_eq!(refused.samples, [WindowSample::EstimatesRequired; 4]);
    q.query.allow_estimates = true;
    let accepted = check(&net, &q);
    assert_eq!(accepted.samples, [FOUND; 4]);
    assert_eq!(accepted.choices[0].at_s, 28_800);
    assert!(accepted.choices[0].candidate.estimated);
}

#[test]
fn transfer_rules_continuations_and_extended_dates_survive_reconstruction() {
    for feed in [
        include_bytes!("fixtures/specific_change.zip").as_slice(),
        include_bytes!("fixtures/through.zip"),
    ] {
        let net = network(feed);
        let mut q = request();
        q.query.at_s = 28_500;
        q.through_s = 28_900;
        q.step_s = 30;
        if feed == include_bytes!("fixtures/through.zip") {
            q.query.limits.rides = 1;
        }
        let w = check(&net, &q);
        assert!(!w.choices.is_empty());
        if q.query.limits.rides == 1 {
            assert!(w.choices.iter().all(|c| {
                c.candidate.journey.boardings == 1
                    && c.candidate
                        .journey
                        .legs
                        .iter()
                        .any(|l| matches!(l,Leg::Transit(t) if t.stay_seated))
            }));
        }
    }
    let net = network(include_bytes!("fixtures/night.zip"));
    let mut q = request();
    q.query.at_s = 86_337;
    q.through_s = 86_339;
    assert!(net.journey_window(&q).is_err());
    q.query.limits.extended_hours = true;
    let w = check(&net, &q);
    assert_eq!(w.samples, [FOUND, FOUND, WindowSample::Unreachable]);
    assert!(w.choices[0].candidate.arrival_s > 86_400);
}

#[test]
fn direct_walking_is_one_choice_and_unlinked_points_are_explicit_misses() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = request();
    q.query.mode = TravelMode::Walk;
    q.query.limits.walk_minutes = 60;
    let w = check(&net, &q);
    assert_eq!(w.samples, [FOUND; 3]);
    assert_eq!(w.choices[0].at_s, q.query.at_s);
    assert_eq!(w.choices[0].candidate.journey.boardings, 0);
    q.query.destination = A;
    assert_eq!(
        check(&net, &q).choices[0]
            .candidate
            .journey
            .duration_seconds,
        0
    );
    q.query.destination = Coordinate::new(0., 0.);
    assert_eq!(check(&net, &q).samples, [WindowSample::Unreachable; 3]);
    q.query.destination = B;
    q.query.limits.max_snap_m = Some(0.);
    assert_eq!(check(&net, &q).distinct, 0);
}

#[test]
fn bound_inputs_before_scanning_and_reject_an_invalid_last_clock() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    for (through, step, limit) in [
        (0, 1, 1),
        (28_737, 0, 1),
        (28_737, 1, 0),
        (28_737, 1, 17),
        (28_993, 1, 1),
        (86_399, u32::MAX, 1),
        (u32::MAX, 1, 1),
    ] {
        let q = JourneyWindowRequest {
            through_s: through,
            step_s: step,
            max_results: limit,
            ..request()
        };
        assert!(net.journey_window(&q).is_err());
    }
    let mut q = request();
    q.step_s = u32::MAX;
    assert_eq!(check(&net, &q).samples, [FOUND]);
    q.step_s = 1;
    q.through_s = q.query.at_s + 255;
    assert_eq!(net.journey_window(&q).unwrap().samples.len(), 256);
    let token = CancelToken::new();
    token.cancel();
    assert!(net.journey_window_with_cancel(&q, &token).is_err());
}

#[test]
fn repeated_boarding_positions_are_distinct_even_on_one_vehicle() {
    let net = network(include_bytes!("fixtures/loop.zip"));
    let mut q = request();
    q.query.at_s = 28_737;
    q.through_s = 28_740;
    let w = check(&net, &q);
    // The later boarding at A uses the second visit to that stop.
    assert_eq!(w.distinct, 2);
    assert_eq!(
        w.samples,
        [
            WindowSample::Found { rank: 2 },
            WindowSample::Found { rank: 2 },
            FOUND,
            FOUND,
        ]
    );
    assert_eq!(
        w.choices[0].candidate.arrival_s,
        w.choices[1].candidate.arrival_s
    );
    assert_eq!(w.choices[0].at_s, 28_740);
    assert_eq!(w.choices[1].at_s, 28_738);
}

#[test]
fn calendars_and_realtime_replacements_keep_their_own_sample_status() {
    let night = network(include_bytes!("fixtures/through_night.zip"));
    let mut q = request();
    q.query.date = 20260717;
    q.query.at_s = 86_100;
    q.through_s = 86_102;
    q.query.limits.rides = 1;
    q.query.limits.adjacent_days = true;
    let w = check(&night, &q);
    assert_eq!(w.samples, [FOUND; 3]);
    assert_eq!(w.choices[0].candidate.arrival_s, 87_601);

    let base = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = request();
    let snapshot = |data: &[u8]| {
        base.with_realtime("line", q.query.date, data, None)
            .unwrap()
    };
    let live = snapshot(include_bytes!("fixtures/delayed.pb"));
    let cancelled = snapshot(include_bytes!("fixtures/cancel.pb"));
    assert_eq!(
        check(&live, &q).samples,
        [
            WindowSample::EstimatesRequired,
            WindowSample::EstimatesRequired,
            WindowSample::Unreachable
        ]
    );
    q.query.allow_estimates = true;
    let journey = check(&live, &q);
    assert_eq!(journey.samples, [FOUND, FOUND, WindowSample::Unreachable]);
    assert!(journey.choices[0].candidate.estimated);
    assert_eq!(
        check(&cancelled, &q).samples,
        [WindowSample::Unreachable; 3]
    );
    assert_eq!(
        check(&base, &q).samples,
        [FOUND, FOUND, WindowSample::Unreachable]
    );
    assert_eq!(check(&live, &q).samples, journey.samples);
}

#[test]
fn warm_walks_never_hide_a_direct_street_outside_the_retained_stop_paths() {
    let net = network(include_bytes!("fixtures/fixture.zip"));
    let mut q = request();
    q.query.destination = Coordinate::new(-77.049, 38.9);
    q.query.limits.walk_minutes = 15;
    for reverse in [false, true] {
        q.query.arrive_by = reverse;
        for _ in 0..4 {
            let w = check(&net, &q);
            assert_eq!(w.distinct, 1);
            assert_eq!(w.choices[0].candidate.journey.boardings, 0);
        }
    }
}
