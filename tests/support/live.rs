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
