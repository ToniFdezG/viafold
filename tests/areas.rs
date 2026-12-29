//! Read all directed permissions before routing on synthetic pedestrian areas.
use viafold::kernel::{
    self as k, AccessProfile, BuildOptions, Mode, Network, RouteParams, StreetEdges, StreetEngine,
};

fn network(profile: AccessProfile, enabled: bool, workers: usize) -> Network {
    let mut options = BuildOptions::default();
    options.profile = profile;
    options.n_threads = workers;
    options.pedestrian_boundaries = enabled;
    k::build_from_bytes(include_bytes!("fixtures/areas.osm.pbf"), &[], &options).unwrap()
}

fn rows(edges: &StreetEdges, way: i64) -> Vec<usize> {
    (0..edges.len())
        .filter(|&i| edges.osm_id(i) == way)
        .collect()
}

#[test]
fn the_outer_ring_connects_a_small_component_before_island_removal() {
    let plain = network(AccessProfile::Standard, false, 1);
    let old = k::street_edges(&plain);
    assert!(rows(&old, 101).is_empty());
    assert!(rows(&old, 102).is_empty());
    assert_eq!(rows(&old, 104).len(), 2);
    for i in rows(&old, 104) {
        assert!(!old.walk(i));
    }
    let graph = network(AccessProfile::Standard, true, 1);
    let bytes = graph.to_bytes();
    assert_eq!(bytes, network(AccessProfile::Standard, true, 4).to_bytes());
    let restored = Network::from_bytes(&bytes).unwrap();
    assert_eq!(bytes, restored.to_bytes());
    let edges = k::street_edges(&restored);
    assert_eq!(edges, k::street_edges(&graph));
    for id in [101, 102] {
        let pair = rows(&edges, id);
        assert_eq!(pair.len(), 2, "outer way {id}");
        for i in pair {
            assert!(edges.walk(i));
            assert!(!edges.car(i) && !edges.bicycle(i));
            assert_eq!(edges.geometry(i).len(), 3);
        }
    }
    assert!(rows(&edges, 103).is_empty(), "inner building");
    assert!(rows(&edges, 104).iter().all(|&i| edges.walk(i)));
    // Bicycle components include walks. A pedestrian route to the
    // main grid can preserve an existing residential way for bikes,
    // while the whole component stays too small for cars.
    assert_eq!(rows(&old, 105).len(), 2);
    assert_eq!(rows(&edges, 105).len(), 2);
    for i in rows(&old, 105) {
        assert!(!old.bicycle(i) && !old.car(i));
    }
    for i in rows(&edges, 105) {
        assert!(edges.walk(i) && edges.bicycle(i) && !edges.car(i));
    }
    let points = [(38.903, -77.030), (38.903, -77.018)];
    let length = edges
        .length_m(rows(&edges, 101)[0])
        .min(edges.length_m(rows(&edges, 102)[0]));
    let mut params = RouteParams::default();
    params.walk_speed = 3.6;
    params.max_trip_duration = 60;
    params.n_threads = 1;
    for engine in [
        StreetEngine::Search,
        StreetEngine::Hierarchy,
        StreetEngine::Auto,
    ] {
        params.engine = engine;
        let times =
            k::street_travel_time_matrix(&restored, &points, &points, Mode::Walk, &params).unwrap();
        for (start, end) in [(0, 1), (1, 0)] {
            let time = times.get(start, end).unwrap();
            assert_eq!(time, (length / 60.0).floor() as u32);
        }
    }
}

#[test]
fn refuse_incomplete_rings_restricted_members_and_late_replacements() {
    for profile in [
        AccessProfile::Standard,
        AccessProfile::StepFree,
        AccessProfile::Wheelchair,
    ] {
        let plain = k::street_edges(&network(profile, false, 2));
        let edges = k::street_edges(&network(profile, true, 2));
        for id in 200..243 {
            let group = rows(&edges, id);
            match id {
                200 | 225 | 235 => assert_eq!(group.len(), 2, "way {id} under {profile:?}"),
                210 | 236 => {
                    assert!(!group.is_empty());
                    assert!(
                        group.iter().all(|&i| !edges.walk(i)),
                        "an isolated ring must stay isolated"
                    );
                }
                214 => {
                    assert_eq!(group.len(), rows(&plain, id).len());
                    assert!(!group.is_empty());
                    assert!(group.iter().all(|&i| !edges.walk(i) && edges.car(i)));
                }
                215 | 216 | 231 if profile == AccessProfile::Standard => assert_eq!(group.len(), 2),
                _ => assert!(group.is_empty(), "way {id} under {profile:?}"),
            }
        }
        let base = |e: &StreetEdges| {
            (0..e.len())
                .filter(|&i| e.osm_id(i) < 100 || e.osm_id(i) == 214)
                .map(|i| {
                    (
                        e.osm_id(i),
                        e.walk(i),
                        e.bicycle(i),
                        e.car(i),
                        e.geometry(i).to_vec(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(base(&plain), base(&edges));
    }
}

#[test]
fn direct_walk_follows_the_perimeter_at_the_exact_limit() {
    use viafold::{Coordinate, Engine, Limits, MatrixMode, RouteRequest};
    let graph = network(AccessProfile::Standard, true, 2);
    let edges = k::street_edges(&graph);
    let length = edges
        .length_m(rows(&edges, 101)[0])
        .min(edges.length_m(rows(&edges, 102)[0]));
    let engine = Engine::new(graph).unwrap();
    let mut query = RouteRequest {
        mode: MatrixMode::Walk,
        origin: Coordinate::new(-77.030, 38.903),
        destination: Coordinate::new(-77.018, 38.903),
        date: 20260715,
        at_s: 28800,
        arrive_by: false,
        policy: Default::default(),
        allow_estimates: false,
        limits: Limits {
            max_snap_m: Some(5.0),
            walk_minutes: 30,
            trip_minutes: 60,
            ..Default::default()
        },
    };
    let baseline = Engine::new(network(AccessProfile::Standard, false, 1)).unwrap();
    for _ in 0..2 {
        for reverse in [false, true] {
            query.arrive_by = reverse;
            query.policy.direct_walk_s = None;
            assert!(baseline.route(&query).unwrap().is_none());
            let candidate = engine.route(&query).unwrap().unwrap();
            assert!(candidate.snaps.iter().all(|s| s.connector_ms == Some(0)));
            let secs = u32::try_from(candidate.journey.duration_seconds).unwrap();
            assert!(
                (f64::from(secs) - length).abs() <= 2.0,
                "{secs} vs {length}"
            );
            assert!(secs > 1100, "no crossing through the inner ring");
            for (cap, accepted) in [(secs - 1, false), (secs, true), (secs + 1, true)] {
                query.policy.direct_walk_s = Some(cap);
                let actual = engine.route(&query).unwrap();
                assert_eq!(actual.is_some(), accepted);
                if let Some(hit) = actual {
                    assert_eq!(hit.journey, candidate.journey);
                }
            }
        }
        std::mem::swap(&mut query.origin, &mut query.destination);
    }
}

#[test]
fn no_candidates_preserve_the_graph_and_broken_input_still_fails() {
    let grid = include_bytes!("fixtures/grid.osm.pbf");
    let input = &[
        ("scheduled.zip", &include_bytes!("fixtures/fixture.zip")[..]),
        ("headways.zip", &include_bytes!("fixtures/headways.zip")[..]),
    ];
    let mut options = BuildOptions::default();
    let before = k::build_from_bytes(grid, input, &options).unwrap();
    options.pedestrian_boundaries = true;
    let after = k::build_from_bytes(grid, input, &options).unwrap();
    assert_eq!(before.to_bytes(), after.to_bytes());
    let source = include_bytes!("fixtures/areas.osm.pbf");
    for cut in [0, 3, source.len() - 1] {
        assert!(k::build_from_bytes(&source[..cut], input, &options).is_err());
    }
}

#[test]
fn the_cli_preserves_order_independent_flags_and_rejects_repeated_options() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("viafold-areas-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::copy("tests/fixtures/areas.osm.pbf", dir.join("areas.osm.pbf")).unwrap();
    fs::copy("tests/fixtures/fixture.zip", dir.join("fixture.zip")).unwrap();
    let mut options = BuildOptions::default();
    options.profile = AccessProfile::StepFree;
    options.pedestrian_boundaries = true;
    let expected = viafold::Engine::build_with_options(&dir, &options).unwrap();
    assert_eq!(expected.info().linked_stops, 3);
    let target = dir.join("test.viafold");
    let build = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_viafold"))
            .arg("build")
            .arg(&dir)
            .arg(&target)
            .args(args)
            .output()
            .unwrap()
    };
    let flag = "--pedestrian-boundaries";
    for invalid in [
        &[flag, flag][..],
        &["--profile", "step_free", "--profile", "standard"],
        &["--profile", flag],
        &[flag, "false"],
        &["--unknown"],
    ] {
        let reply = build(invalid);
        assert!(!reply.status.success());
        assert!(!target.exists());
        assert!(!String::from_utf8_lossy(&reply.stderr).contains(dir.to_str().unwrap()));
    }
    for args in [
        [flag, "--profile", "step_free"],
        ["--profile", "step_free", flag],
    ] {
        assert!(build(&args).status.success());
        let graph = viafold::Engine::load(&target).unwrap();
        assert_eq!(graph.network().to_bytes(), expected.network().to_bytes());
        fs::remove_file(&target).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_nearer_street_can_require_an_earlier_start_to_make_the_same_bus() {
    use viafold::{Coordinate, Engine, Limits, MatrixMode, RouteRequest};
    for (enabled, approach) in [(false, 3103), (true, 3195)] {
        let mut options = BuildOptions::default();
        options.pedestrian_boundaries = enabled;
        let graph = k::build_from_bytes(
            include_bytes!("fixtures/areas.osm.pbf"),
            &[("fixture.zip", include_bytes!("fixtures/fixture.zip"))],
            &options,
        )
        .unwrap();
        let engine = Engine::new(graph).unwrap();
        let mut query = RouteRequest {
            mode: MatrixMode::Transit,
            origin: Coordinate::new(-77.018, 38.903),
            destination: Coordinate::new(-77.04, 38.905),
            date: 20260715,
            at_s: 29401,
            arrive_by: true,
            policy: Default::default(),
            allow_estimates: false,
            limits: Limits {
                walk_minutes: 60,
                trip_minutes: 120,
                rides: 1,
                ..Default::default()
            },
        };
        query.policy.direct_walk_s = Some(0);
        query.policy.board_slack_s = 0;
        // The bus runs 08:00 to 08:10. One more second reaches the street.
        // Compare an off-street estimate to the actual path around the ring.
        let latest = 28800 - approach;
        let hit = engine.route(&query).unwrap().unwrap();
        assert_eq!(hit.departure_s, latest);
        assert_eq!(
            hit.snaps[0].connector_ms,
            Some(if enabled { 0 } else { 1_037_000 })
        );
        for (limit, start) in [(29400, None), (29401, Some(latest)), (29402, Some(latest))] {
            query.at_s = limit;
            assert_eq!(engine.route(&query).unwrap().map(|r| r.departure_s), start);
        }
        query.arrive_by = false;
        for (start, end) in [(latest - 1, 29401), (latest, 29401), (latest + 1, 32026)] {
            query.at_s = start;
            let trip = engine.route(&query).unwrap().unwrap();
            assert_eq!(trip.arrival_s, end);
            assert!(!trip.estimated);
        }
    }
}
