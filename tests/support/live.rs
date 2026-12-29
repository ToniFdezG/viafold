//! Test the same publication path used by the local stream and the HTTP timer.
use super::*;
use std::fs;
use viafold::kernel::build_from_bytes;

fn options(args: &[&str]) -> Result<(Sources, Vec<OsString>), String> {
    Sources::split(&args.iter().map(OsString::from).collect::<Vec<_>>())
}

#[test]
fn operator_options_are_bounded_and_do_not_swallow_server_flags() {
    for bad in [
        &["--updates", "x", "20200515"][..],
        &["--updates", "", "20200515", "x"],
        &["--updates", "x", "bad", "x"],
        &["--max-age-s"],
        &["--max-age-s", "-1"],
        &["--port"],
    ] {
        assert!(options(bad).is_err());
    }
    let many = ["--updates", "x", "20260715", "missing.pb"].repeat(33);
    assert!(options(&many).is_err());
    let (src, other) = options(&[
        "--port",
        "0",
        "--updates",
        "city",
        "20260715",
        "file",
        "--max-age-s",
        "90",
        "--workers",
        "2",
    ])
    .unwrap();
    assert_eq!(other, ["--port", "0", "--workers", "2"]);
    assert_eq!(src.max_age_s, Some(90));
    assert_eq!(src.files.len(), 1);
}

#[test]
fn readers_keep_one_revision_and_failed_sources_never_publish() {
    let path = std::env::temp_dir().join(format!("viafold-updates-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let network = path.join("service.viafold");
    let base = Engine::new(
        build_from_bytes(
            include_bytes!("../fixtures/grid.osm.pbf"),
            &[
                ("one.zip", include_bytes!("../fixtures/fixture.zip")),
                ("two.zip", include_bytes!("../fixtures/fixture.zip")),
            ],
            &Default::default(),
        )
        .unwrap(),
    )
    .unwrap();
    base.save_new(&network).unwrap();
    assert!(Graph::from(base).refresh().is_err());
    let a = path.join("one.pb");
    let b = path.join("two.pb");
    let sources = || {
        options(&[
            "--updates",
            "one",
            "20260715",
            a.to_str().unwrap(),
            "--updates",
            "two",
            "20260715",
            b.to_str().unwrap(),
        ])
        .unwrap()
        .0
    };
    assert!(Graph::load(&network, sources()).is_err());
    fs::write(&a, include_bytes!("../fixtures/delayed.pb")).unwrap();
    fs::write(&b, include_bytes!("../fixtures/reset.pb")).unwrap();
    let graph = Graph::load(&network, sources()).unwrap();
    let pinned = graph.read().unwrap();
    assert_eq!(pinned.snapshots().len(), 2);
    assert_eq!(pinned.alerts().unwrap().len(), 1);
    // Keep warm timetable and egress caches when no source bytes changed.
    assert!(Arc::ptr_eq(&pinned, &graph.refresh().unwrap()));
    fs::write(&a, include_bytes!("../fixtures/cancel.pb")).unwrap();
    for invalid in [
        include_bytes!("../fixtures/mixed.pb").as_slice(),
        include_bytes!("../fixtures/older.pb"),
        include_bytes!("../fixtures/no-clock.pb"),
    ] {
        fs::write(&b, invalid).unwrap();
        assert!(graph.refresh().is_err());
        assert!(Arc::ptr_eq(&pinned, &graph.read().unwrap()));
    }
    fs::write(&b, include_bytes!("../fixtures/position.pb")).unwrap();
    let changed = graph.refresh().unwrap();
    assert!(Arc::ptr_eq(&changed, &graph.read().unwrap()));
    assert_eq!(changed.snapshots()[0].cancelled, 1);
    assert_eq!(changed.snapshots()[1].vehicle_positions, 1);
    assert!(changed.alerts().unwrap().is_empty());
    assert_eq!(pinned.snapshots()[0].cancelled, 0);
    assert_eq!(pinned.alerts().unwrap().len(), 1);
    let mut stale = sources();
    stale.max_age_s = Some(0);
    assert!(stale.fresh(&graph.base).is_err());
    let no_time = graph
        .base
        .with_realtime(
            "one",
            20260715,
            include_bytes!("../fixtures/no-clock.pb"),
            None,
        )
        .unwrap();
    assert!(stale.fresh(&no_time).is_err());
    fs::remove_dir_all(&path).unwrap();
}

#[test]
fn active_matrix_readers_keep_the_same_timetable_between_chunks() {
    use std::{sync::mpsc, time::Duration};

    let dir = std::env::temp_dir().join(format!("viafold-matrix-updates-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("updates.pb");
    fs::write(&file, include_bytes!("../fixtures/delayed.pb")).unwrap();
    let sources = options(&["--updates", "line", "20260715", file.to_str().unwrap()])
        .unwrap()
        .0;
    let base = Engine::new(
        build_from_bytes(
            include_bytes!("../fixtures/grid.osm.pbf"),
            &[("line.zip", include_bytes!("../fixtures/fixture.zip"))],
            &Default::default(),
        )
        .unwrap(),
    )
    .unwrap()
    .with_routing_threads(8, 10)
    .unwrap();
    let graph = Graph::with_sources(base, sources).unwrap();
    let query: viafold::MatrixRequest = serde_json::from_value(serde_json::json!({
        "date": 20260715, "departures_s": [28500, 28500],
        "origins": [[-77.05,38.9],[-77.05,38.9],[-77.05,38.9]],
        "destinations": [[-77.04,38.905],[-77.03,38.91]],
        "cell_budget": 2, "limits": {"walk_minutes":5,"trip_minutes":60,"rides":2,"threads":8}
    }))
    .unwrap();

    // Pause four readers after their first row. Each sends its own
    // release handle. A failed reader cannot strand the other workers.
    const LIMIT: Duration = Duration::from_secs(30);
    type Pause = mpsc::Sender<mpsc::Sender<()>>;
    let read = |expected: [Option<u32>; 2], paused: Option<Pause>| {
        let mut rows = 0;
        graph
            .read()
            .unwrap()
            .matrix(&query, |row| {
                assert_eq!(row.minutes, expected);
                if let (0, Some(ready)) = (rows, &paused) {
                    let (release, resume) = mpsc::channel();
                    ready.send(release).unwrap();
                    resume.recv_timeout(LIMIT).unwrap();
                }
                rows += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(rows, 6);
    };
    std::thread::scope(|scope| {
        let (ready, paused) = mpsc::channel();
        for _ in 0..4 {
            let tx = ready.clone();
            scope.spawn(move || read([Some(15), Some(37)], Some(tx)));
        }
        drop(ready);
        let releases = [(); 4].map(|_| paused.recv_timeout(LIMIT).unwrap());
        fs::write(&file, include_bytes!("../fixtures/cancel.pb")).unwrap();
        graph.refresh().unwrap();
        std::thread::scope(|fresh| {
            for _ in 0..4 {
                fresh.spawn(|| read([None, None], None));
            }
        });
        for release in releases {
            release.send(()).unwrap();
        }
    });
    read([None, None], None);
    fs::remove_dir_all(dir).unwrap();
}

// Apply the age policy after loading the historical test snapshot.
#[cfg(feature = "http")]
impl Graph {
    pub(crate) fn require_current_snapshot(&mut self) {
        self.sources.max_age_s = Some(0);
    }
}

#[cfg(feature = "http")]
#[test]
fn readiness_never_waits_for_publication() {
    let net = build_from_bytes(
        include_bytes!("../fixtures/grid.osm.pbf"),
        &[],
        &Default::default(),
    )
    .unwrap();
    let graph = Graph::from(Engine::new(net).unwrap());
    assert!(graph.ready());
    let publishing = graph.active.write().unwrap();
    assert!(!graph.ready());
    drop(publishing);
    assert!(graph.ready());
}
