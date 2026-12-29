//! Content identity is independent of timestamps and directory location.
use super::Case;
use std::fs;
use viafold::{
    AccessProfile,
    BuildStatus::{self, Created, Rebuilt, Reused},
    Engine, TimetableRequest,
    kernel::{self as k, BuildInputs, BuildOptions},
};

impl Case {
    fn target(&self) -> std::path::PathBuf {
        self.0.join("network.viafold")
    }
    #[track_caller]
    fn cached(&self, opts: &BuildOptions, expected: BuildStatus) -> Engine {
        let (engine, status) = Engine::build_cached(self.source(), self.target(), opts).unwrap();
        assert_eq!(status, expected);
        assert_eq!(
            engine.network().to_bytes(),
            fs::read(self.target()).unwrap()
        );
        let mut plain = k::build_from_dir(self.source(), opts).unwrap();
        plain.set_note(BuildInputs::CACHE_NOTE, key(&engine));
        assert_eq!(engine.network().to_bytes(), plain.to_bytes());
        assert_eq!(engine.warnings(), Engine::new(plain).unwrap().warnings());
        engine
    }

    fn replace(&self, file: &str, fixture: &str) {
        let path = self.source().join(file);
        let before = path.metadata().unwrap();
        self.add(fixture, file);
        let stamp = before.modified().unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        let after = path.metadata().unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), stamp);
    }
}

fn key(engine: &Engine) -> &str {
    engine.network().note(BuildInputs::CACHE_NOTE).unwrap()
}
fn departure(engine: &Engine, feed: &str) -> i32 {
    engine
        .timetable(&TimetableRequest {
            date: 20260715,
            feed: feed.into(),
            trip: "T1".into(),
            interpolation: Default::default(),
        })
        .unwrap()
        .unwrap()
        .calls[0]
        .departure_s
}

#[test]
fn same_length_and_timestamp_do_not_hide_a_different_timetable_or_map() {
    let c = Case::new();
    let opts = c.options();
    c.add("fixture.zip", "service.zip");
    let day = c.cached(&opts, Created);
    assert_eq!(departure(&day, "service"), 8 * 3600);
    let unchanged = c.cached(&opts, Reused);
    assert_eq!(key(&day), key(&unchanged));
    c.replace("service.zip", "night.zip");
    let night = c.cached(&opts, Rebuilt);
    assert_eq!(departure(&night, "service"), 24 * 3600);
    assert_eq!(departure(&day, "service"), 8 * 3600);
    assert_ne!(key(&night), key(&day));
    let again = c.cached(&opts, Reused);
    assert_eq!(departure(&again, "service"), 24 * 3600);
    c.replace("service.zip", "fixture.zip");
    assert_eq!(key(&c.cached(&opts, Rebuilt)), key(&day));

    let streets = Case::new();
    streets.add("station_tunnel.osm.pbf", "map.pbf");
    let old = streets.cached(&opts, Created);
    streets.replace("map.pbf", "station_covered.osm.pbf");
    let new = streets.cached(&opts, Rebuilt);
    assert_ne!(key(&old), key(&new));
    assert_eq!(new.info().stops, 0);
}

#[test]
fn filenames_settings_and_feed_membership_affect_reuse() {
    let c = Case::new();
    let mut opts = c.options();
    c.add("fixture.zip", "before.zip");
    let base = c.cached(&opts, Created);
    let dir = c.source();
    fs::rename(dir.join("before.zip"), dir.join("after.zip")).unwrap();
    let renamed = c.cached(&opts, Rebuilt);
    assert_ne!(key(&base), key(&renamed));
    assert_eq!(departure(&renamed, "after"), 8 * 3600);
    let moved = c.0.join("another");
    fs::rename(&dir, &moved).unwrap();
    let (_, status) = Engine::build_cached(&moved, c.target(), &opts).unwrap();
    assert_eq!(status, Reused);
    fs::rename(&moved, &dir).unwrap();
    fs::write(dir.join("unused.tif"), b"ignored").unwrap();
    fs::write(dir.join("ignored.ZIP"), b"ignored").unwrap();
    assert_eq!(key(&c.cached(&opts, Reused)), key(&renamed));
    c.add("night.zip", "second.zip");
    assert_eq!(departure(&c.cached(&opts, Rebuilt), "second"), 86400);
    fs::remove_file(dir.join("second.zip")).unwrap();
    assert_eq!(key(&c.cached(&opts, Rebuilt)), key(&renamed));
    opts.profile = AccessProfile::StepFree;
    assert_eq!(
        c.cached(&opts, Rebuilt).network().access_profile(),
        opts.profile
    );
    opts.n_threads = 2;
    c.cached(&opts, Rebuilt);
    opts.pedestrian_boundaries = true;
    c.cached(&opts, Rebuilt);
    opts.ignore_gtfs_errors = true;
    c.cached(&opts, Rebuilt);
    c.cached(&opts, Reused);
    opts.elevation = k::Elevation::Minetti;
    assert!(Engine::build_cached(&dir, c.target(), &opts).is_err());
    fs::remove_file(dir.join("unused.tif")).unwrap();
    c.cached(&opts, Rebuilt);
}

#[test]
fn a_truncated_build_or_invalid_input_leaves_readers_on_the_old_graph() {
    let c = Case::new();
    let opts = c.options();
    c.add("fixture.zip", "city.zip");
    let base = c.cached(&opts, Created);
    let saved = base.network().to_bytes();
    let part = c.0.join("network.viafold.77-12.part");
    fs::write(&part, &saved[..saved.len() / 2]).unwrap();
    assert_eq!(key(&c.cached(&opts, Reused)), key(&base));
    for bytes in [
        include_bytes!("../fixtures/invalid_records.zip").as_slice(),
        b"partial archive",
    ] {
        fs::write(c.source().join("city.zip"), bytes).unwrap();
        assert!(Engine::build_cached(c.source(), c.target(), &opts).is_err());
        assert_eq!(fs::read(c.target()).unwrap(), saved);
        assert_eq!(
            departure(&Engine::load(c.target()).unwrap(), "city"),
            8 * 3600
        );
    }
    c.add("night.zip", "city.zip");
    assert_eq!(departure(&c.cached(&opts, Rebuilt), "city"), 24 * 3600);
    assert_eq!(fs::read(part).unwrap(), &saved[..saved.len() / 2]);
}

#[test]
fn existing_files_are_never_adopted_or_repaired_by_guessing() {
    let c = Case::new();
    let opts = c.options();
    c.add("fixture.zip", "city.zip");
    let target = c.target();
    let refused = |data: &[u8]| {
        fs::write(&target, data).unwrap();
        assert!(Engine::build_cached(c.source(), &target, &opts).is_err());
        assert_eq!(fs::read(&target).unwrap(), data);
    };
    refused(b"keep");
    let mut plain = k::build_from_dir(c.source(), &opts).unwrap();
    refused(&plain.to_bytes());
    plain.set_note(BuildInputs::CACHE_NOTE, "v1:not-a-valid-key");
    refused(&plain.to_bytes());
    fs::remove_file(&target).unwrap();
    let engine = c.cached(&opts, Created);
    let mut damaged = engine.network().to_bytes();
    *damaged.last_mut().unwrap() ^= 1;
    refused(&damaged);
    let changed = k::apply_transit_scenario(
        engine.network(),
        &[k::TransitModification::remove_trips(["R2"])],
    )
    .unwrap();
    refused(&changed.to_bytes());
    let mut copy = changed.clone();
    copy.set_note(BuildInputs::CACHE_NOTE, key(&engine));
    refused(&copy.to_bytes());
    let mut profile = opts.clone();
    profile.profile = AccessProfile::StepFree;
    let mut wrong = k::build_from_dir(c.source(), &profile).unwrap();
    wrong.set_note(BuildInputs::CACHE_NOTE, key(&engine));
    refused(&wrong.to_bytes());
    assert!(Engine::build_cached(c.source(), c.source().join("city.zip"), &opts).is_err());
    assert_eq!(
        fs::read(c.source().join("city.zip")).unwrap(),
        include_bytes!("../fixtures/fixture.zip")
    );
}

#[test]
fn concurrent_builds_have_one_publisher_and_keep_loaded_readers() {
    let c = Case::new();
    let opts = c.options();
    c.add("fixture.zip", "city.zip");
    let group = |expected| {
        let start = std::sync::Barrier::new(6);
        std::thread::scope(|scope| {
            let tasks: Vec<_> = (0..6)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        Engine::build_cached(c.source(), c.target(), &opts).unwrap()
                    })
                })
                .collect();
            let results: Vec<_> = tasks.into_iter().map(|t| t.join().unwrap()).collect();
            assert_eq!(results.iter().filter(|x| x.1 == expected).count(), 1);
            assert_eq!(results.iter().filter(|x| x.1 == Reused).count(), 5);
            let graph = fs::read(c.target()).unwrap();
            for (engine, _) in &results {
                assert_eq!(engine.network().to_bytes(), graph);
            }
            results.into_iter().next().unwrap().0
        })
    };
    let original = group(Created);
    c.replace("city.zip", "night.zip");
    let latest = group(Rebuilt);
    assert_eq!(departure(&latest, "city"), 86400);
    assert_eq!(departure(&original, "city"), 28800);
}

#[cfg(unix)]
#[test]
fn neither_target_nor_lock_can_redirect_reuse() {
    use std::os::unix::fs::symlink;
    let c = Case::new();
    let opts = c.options();
    let target = c.target();
    let lock = c.0.join("network.viafold.lock");
    let victim = c.0.join("keep");
    fs::write(&victim, b"original").unwrap();
    for path in [&target, &lock] {
        symlink(&victim, path).unwrap();
        assert!(Engine::build_cached(c.source(), &target, &opts).is_err());
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
        assert_eq!(fs::read(&victim).unwrap(), b"original");
        if lock.exists() {
            fs::remove_file(&lock).unwrap();
        }
    }
    fs::write(&lock, b"reserved").unwrap();
    assert!(Engine::build_cached(c.source(), &target, &opts).is_err());
    assert!(!target.exists());
    assert_eq!(fs::read(&lock).unwrap(), b"reserved");
}

#[test]
fn cli_reuse_is_explicit_and_commutes_with_profile_flags() {
    use std::process::Command;
    let c = Case::new();
    c.add("station_minimum.zip", "change.zip");
    let target = c.target();
    let command = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_viafold"))
            .arg("build")
            .arg(c.source())
            .arg(&target)
            .args(flags)
            .output()
            .unwrap()
    };
    let get = |flags: &[&str], status: &str| {
        let p = command(flags);
        assert!(p.status.success());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&p.stdout).unwrap(),
            serde_json::json!({"status":status})
        );
        p.stderr
    };
    let warnings = get(&["--reuse"], "created");
    assert!(!warnings.is_empty());
    assert_eq!(warnings, get(&["--reuse"], "reused"));
    let old = fs::read(&target).unwrap();
    for flags in [
        &[][..],
        &["--reuse", "--reuse"],
        &["--reuse", "--invalid"],
        &["--profile", "--reuse"],
    ] {
        let p = command(flags);
        assert!(!p.status.success());
        assert!(p.stdout.is_empty());
        assert_eq!(fs::read(&target).unwrap(), old);
    }
    get(
        &[
            "--profile",
            "step_free",
            "--pedestrian-boundaries",
            "--reuse",
        ],
        "rebuilt",
    );
    get(
        &[
            "--reuse",
            "--pedestrian-boundaries",
            "--profile",
            "step_free",
        ],
        "reused",
    );
    let mut opts = c.options();
    opts.pedestrian_boundaries = true;
    opts.profile = AccessProfile::StepFree;
    c.cached(&opts, Reused);
}

#[test]
fn processes_serialize_publication_and_reuse_a_complete_graph() {
    use std::process::{Command, Stdio};
    let c = Case::new();
    c.add("fixture.zip", "transit.zip");
    let jobs = (0..4)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_viafold"))
                .arg("build")
                .arg(c.source())
                .arg(c.target())
                .arg("--reuse")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect::<Vec<_>>();
    let mut out = jobs
        .into_iter()
        .map(|job| {
            let p = job.wait_with_output().unwrap();
            assert!(p.status.success());
            let reply: serde_json::Value = serde_json::from_slice(&p.stdout).unwrap();
            reply["status"].as_str().unwrap().to_string()
        })
        .collect::<Vec<_>>();
    out.sort();
    assert_eq!(out, ["created", "reused", "reused", "reused"]);
    c.cached(&c.options(), Reused);
}
