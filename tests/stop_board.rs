//! Independent, service-second examples for pickup and drop-off boards.
use serde_json::json;
use viafold::kernel::{BuildOptions, Network, build_from_bytes};
use viafold::{AccessProfile, CancelToken, Engine, Interpolation, StopBoardRequest, StopEvent};

const DAY: u32 = 20260715;
const BASIC: &[u8] = include_bytes!("fixtures/fixture.zip");
const LOOP: &[u8] = include_bytes!("fixtures/loop.zip");

fn build(feeds: &[(&str, &[u8])], profile: AccessProfile) -> Engine {
    let mut opts = BuildOptions::default();
    opts.profile = profile;
    let base = build_from_bytes(include_bytes!("fixtures/grid.osm.pbf"), feeds, &opts).unwrap();
    Engine::new(Network::from_bytes(&base.to_bytes()).unwrap()).unwrap()
}
fn line(bytes: &[u8]) -> Engine {
    build(&[("line.zip", bytes)], AccessProfile::Standard)
}
fn query(stop: &str) -> StopBoardRequest {
    serde_json::from_value(json!({
        "date":DAY,"feed":"line","stop":stop,"start_s":0,"end_s":86400
    }))
    .unwrap()
}
fn times(net: &Engine, q: &StopBoardRequest) -> Vec<i32> {
    net.stop_board(q)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.time_s.unwrap())
        .collect()
}

#[test]
fn loop_calls_preserve_sequence_and_do_not_list_terminal_pickups() {
    let net = line(LOOP);
    let mut q = query("A");
    let r = net.stop_board(&q).unwrap();
    assert_eq!(r.name, Some("Αγορά"));
    assert_eq!(
        (r.matched, r.excluded_estimates, r.truncated),
        (2, 0, false)
    );
    assert_eq!(
        r.entries
            .iter()
            .map(|e| (e.time_s, e.stop_sequence))
            .collect::<Vec<_>>(),
        [(Some(28800), 0), (Some(29310), 42)]
    );
    assert!(
        r.entries
            .iter()
            .all(|e| e.trip == "loop" && !e.estimated && e.period.is_none())
    );
    q.start_s = 28800;
    q.end_s = 29310;
    assert_eq!(times(&net, &q), [28800]);
    q.start_s = 29310;
    q.end_s += 1;
    assert_eq!(times(&net, &q), [29310]);
    q.event = StopEvent::Arrival;
    assert!(times(&net, &q).is_empty());
    q.start_s = 0;
    assert_eq!(times(&net, &q), [29280]);
    assert!(times(&net, &query("B")).is_empty());
    assert!(
        times(
            &net,
            &StopBoardRequest {
                event: StopEvent::Arrival,
                ..query("A")
            }
        )
        .iter()
        .all(|t| *t > 28800)
    );
}

#[test]
fn namespaces_dates_and_access_permissions_select_only_eligible_calls() {
    let net = build(
        &[
            ("line.zip", LOOP),
            ("other.zip", include_bytes!("fixtures/weekday.zip")),
        ],
        AccessProfile::Standard,
    );
    let mut q = query("H:1");
    assert_eq!(times(&net, &q), [29040]);
    q.date = 20260716;
    assert!(times(&net, &q).is_empty());
    q.date = 20260718;
    assert_eq!(times(&net, &q), [29040]);
    q.feed = "other".into();
    assert_eq!(times(&net, &q), [29700, 30300]);
    q.event = StopEvent::Arrival;
    assert_eq!(times(&net, &q), [29400, 29520]);
    q.stop = "H".into();
    assert!(times(&net, &q).is_empty());
    let wheel = build(&[("line.zip", BASIC)], AccessProfile::Wheelchair);
    assert!(times(&wheel, &query("A")).is_empty());
    let step_free = build(&[("line.zip", BASIC)], AccessProfile::StepFree);
    assert_eq!(times(&step_free, &query("A")), [28800]);
}

#[test]
fn exact_frequency_intersects_half_open_windows_at_each_stop() {
    let net = line(include_bytes!("fixtures/frequency_dwell.zip"));
    for (stop, event, shift) in [
        ("A", StopEvent::Departure, 0),
        ("H:1", StopEvent::Arrival, 600),
    ] {
        let mut q = StopBoardRequest {
            event,
            ..query(stop)
        };
        let base = 28800 + shift;
        for lo in [
            base - 1,
            base,
            base + 1,
            base + 299,
            base + 300,
            base + 301,
            base + 600,
        ] {
            for hi in [
                base,
                base + 1,
                base + 300,
                base + 301,
                base + 600,
                base + 700,
            ] {
                if hi <= lo {
                    continue;
                }
                q.start_s = lo;
                q.end_s = hi;
                let wanted: Vec<_> = [base, base + 300]
                    .into_iter()
                    .filter(|v| (lo..hi).contains(v))
                    .map(|v| v as i32)
                    .collect();
                assert_eq!(times(&net, &q), wanted);
            }
        }
        q.start_s = 0;
        q.max_results = 1;
        let r = net.stop_board(&q).unwrap();
        assert_eq!((r.matched, r.truncated, r.entries.len()), (2, true, 1));
        let p = r.entries[0].period.unwrap();
        assert!(p.exact);
        assert_eq!(
            (p.start_s, p.end_s, p.headway_s),
            (base as i32, base as i32 + 600, 300)
        );
    }
}

#[test]
fn never_invent_a_vehicle_on_a_headway_only_interval() {
    let net = line(include_bytes!("fixtures/headway_dwell.zip"));
    let mut q = query("A");
    let r = net.stop_board(&q).unwrap();
    assert_eq!(
        (r.matched, r.excluded_estimates, r.truncated),
        (0, 1, false)
    );
    q.allow_estimates = true;
    q.start_s = 29001;
    q.end_s = 29002;
    let r = net.stop_board(&q).unwrap();
    let [e] = r.entries.as_slice() else {
        panic!("expected a period")
    };
    assert!(e.time_s.is_none() && e.estimated);
    let p = e.period.unwrap();
    assert!(!p.exact);
    assert_eq!((p.start_s, p.end_s, p.headway_s), (28800, 29400, 300));
    q.start_s = 29400;
    q.end_s = 29401;
    assert!(net.stop_board(&q).unwrap().entries.is_empty());
}

#[test]
fn keep_predictions_separate_and_apply_cancellations_and_skips_on_their_date() {
    let base = line(BASIC);
    let mut q = query("X");
    let changes = base
        .with_realtime("line", DAY, include_bytes!("fixtures/delayed.pb"), None)
        .unwrap();
    let loaded = Engine::new(Network::from_bytes(&changes.network().to_bytes()).unwrap()).unwrap();
    for updated in [&changes, &loaded] {
        let r = updated.stop_board(&q).unwrap();
        assert_eq!((r.matched, r.excluded_estimates), (0, 1));
        q.allow_estimates = true;
        let r = updated.stop_board(&q).unwrap();
        assert_eq!((r.matched, r.excluded_estimates), (1, 0));
        let e = r.entries[0];
        assert_eq!((e.trip, e.time_s), ("T2", Some(29820)));
        assert!(e.evidence.realtime && e.estimated);
        q.allow_estimates = false;
        q.date += 1;
        assert_eq!(times(updated, &q), [29700]);
        q.date = DAY;
    }
    assert_eq!(times(&base, &q), [29700]);
    let cancelled = base
        .with_realtime("line", DAY, include_bytes!("fixtures/cancel.pb"), None)
        .unwrap();
    assert!(times(&cancelled, &query("A")).is_empty());
    let skip = line(LOOP)
        .with_realtime("line", DAY, include_bytes!("fixtures/skipped.pb"), None)
        .unwrap();
    assert_eq!(times(&skip, &query("A")), [28800]);
    assert!(
        times(
            &skip,
            &StopBoardRequest {
                event: StopEvent::Arrival,
                ..query("A")
            }
        )
        .is_empty()
    );
}

#[test]
fn interpolation_evidence_and_count_before_the_output_limit() {
    let net = line(include_bytes!("fixtures/evidence.zip"));
    let mut q = query("M");
    let r = net.stop_board(&q).unwrap();
    assert_eq!((r.matched, r.excluded_estimates), (1, 1));
    assert_eq!(r.entries[0].trip, "T3");
    q.allow_estimates = true;
    q.interpolation = Interpolation::EqualStops;
    q.max_results = 1;
    let r = net.stop_board(&q).unwrap();
    assert_eq!((r.matched, r.excluded_estimates, r.truncated), (2, 0, true));
    let event = r.entries[0];
    assert_eq!((event.trip, event.time_s), ("T1", Some(29100)));
    assert!(event.estimated && event.evidence.missing);
    assert_eq!(
        event.evidence.interpolation,
        Some(Interpolation::EqualStops)
    );
    q.interpolation = Interpolation::Distance;
    assert_ne!(times(&net, &q), [29100]);
}

#[test]
fn neighboring_days_use_elapsed_time_through_both_clock_changes() {
    let net = line(include_bytes!("fixtures/cross_calendar.zip"));
    for (date, next, hours) in [
        (20260717, 20260718, 24),
        (20260307, 20260308, 23),
        (20261031, 20261101, 25),
        (20261231, 20270101, 24),
    ] {
        let mut q = StopBoardRequest {
            date,
            start_s: 22 * 3600,
            end_s: 27 * 3600,
            ..query("H:1")
        };
        assert!(times(&net, &q).is_empty());
        q.adjacent_days = true;
        let first = hours * 3600 + 600;
        let r = net.stop_board(&q).unwrap();
        assert_eq!(times(&net, &q), [first, first + 3600]);
        assert!(
            r.entries
                .iter()
                .all(|e| e.service_date == next && e.service_offset_s == hours * 3600)
        );
        q.event = StopEvent::Arrival;
        assert_eq!(times(&net, &q), [86700, 86760]);
    }
    let previous = StopBoardRequest {
        date: 20260718,
        adjacent_days: true,
        event: StopEvent::Arrival,
        start_s: 0,
        end_s: 361,
        ..query("H:1")
    };
    assert_eq!(times(&net, &previous), [300, 360]);
    let r = net.stop_board(&previous).unwrap();
    assert!(
        r.entries
            .iter()
            .all(|e| e.service_date == 20260717 && e.service_offset_s == -86400)
    );
    let f = line(include_bytes!("fixtures/cross_frequency.zip"));
    let q = StopBoardRequest {
        date: 20260717,
        adjacent_days: true,
        allow_estimates: true,
        start_s: 87010,
        end_s: 87011,
        ..query("H:1")
    };
    let r = f.stop_board(&q).unwrap();
    assert_eq!(r.matched, 1);
    let entry = r.entries[0];
    assert_eq!((entry.service_date, entry.time_s), (20260718, None));
    let period = entry.period.unwrap();
    assert_eq!((period.start_s, period.end_s), (87000, 88200));
}

#[test]
fn error_and_cancellation_do_not_look_like_empty_service() {
    let net = line(BASIC);
    let q = query("A");
    let token = CancelToken::new();
    token.cancel();
    assert!(
        net.stop_board_with_cancel(&q, &token)
            .unwrap_err()
            .contains("cancelled")
    );
    assert!(build(&[], AccessProfile::Standard).stop_board(&q).is_err());
    for invalid in [
        StopBoardRequest {
            date: 20260229,
            ..q.clone()
        },
        StopBoardRequest {
            start_s: 86400,
            ..q.clone()
        },
        StopBoardRequest {
            end_s: 172801,
            ..q.clone()
        },
        StopBoardRequest {
            max_results: 0,
            ..q.clone()
        },
        StopBoardRequest {
            max_results: 4097,
            ..q.clone()
        },
        StopBoardRequest {
            stop: "unknown".into(),
            ..q.clone()
        },
        StopBoardRequest {
            feed: "unknown".into(),
            ..q.clone()
        },
    ] {
        assert!(net.stop_board(&invalid).is_err());
    }
    assert!(
        serde_json::from_value::<StopBoardRequest>(
            json!({"date":DAY,"feed":"line","stop":"A","start_s":0,"end_s":1,"arrive_by":true})
        )
        .is_err()
    );
}

#[test]
fn bound_materialization_for_dense_periods_and_keep_ties_deterministic() {
    let net = line(include_bytes!("fixtures/dense_frequency.zip"));
    for from in [0, 1, 36001, 86397, 86399] {
        let q = StopBoardRequest {
            start_s: from,
            max_results: 3,
            ..query("A")
        };
        let r = net.stop_board(&q).unwrap();
        let count = u64::from(86400 - from) * 2;
        assert_eq!((r.matched, r.truncated), (count, count > 3));
        let want: Vec<_> = (from..86400)
            .flat_map(|t| ["A:1", "A:2"].map(|id| (Some(t as i32), id)))
            .take(q.max_results)
            .collect();
        assert_eq!(
            r.entries
                .iter()
                .map(|e| (e.time_s, e.trip))
                .collect::<Vec<_>>(),
            want
        );
    }
}
