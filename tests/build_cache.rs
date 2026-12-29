//! Source identity for trusted, reusable imports.
#[path = "build_cache/reuse.rs"]
mod reuse;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use viafold::kernel::{self as k, TransitModification as Change};

#[test]
fn derived_timetables_keep_caller_notes_without_claiming_the_base_import() {
    let mut net = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("city.zip", include_bytes!("fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap();
    let key = k::BuildInputs::CACHE_NOTE;
    net.set_note(key, "base");
    net.set_note("owner", "example");
    let changed = k::apply_transit_scenario(&net, &[Change::remove_trips(["R2"])]).unwrap();
    let extra = k::apply_transit_scenario(
        &net,
        &[Change::add_stops([k::NewStop::new("new", 38.905, -77.04)])],
    )
    .unwrap();
    let updated = k::apply_trip_updates(
        &net,
        "city",
        20260715,
        &[k::TripUpdate {
            trip: "T2".into(),
            delay_s: Some(120),
            ..Default::default()
        }],
    )
    .unwrap();
    let window = k::calendar_window(&net, 20260715, &[(20260716, 86400)], 95000).unwrap();
    for variant in [&changed, &extra, &updated, window.network()] {
        assert_eq!(variant.note("owner"), Some("example"));
        assert_eq!(variant.note(key), None);
    }
    assert_eq!(net.note(key), Some("base"));
    assert_eq!(
        k::Network::from_bytes(&net.to_bytes()).unwrap().note(key),
        Some("base")
    );
}

struct Case(PathBuf);
impl Case {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vf-build-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let case = Self(dir);
        fs::create_dir(case.source()).unwrap();
        case.add("grid.osm.pbf", "map.pbf");
        case
    }
    fn source(&self) -> PathBuf {
        self.0.join("sources")
    }
    fn add(&self, fixture: &str, name: &str) {
        fs::copy(
            Path::new("tests/fixtures").join(fixture),
            self.source().join(name),
        )
        .unwrap();
    }
    fn options(&self) -> k::BuildOptions {
        let mut o = k::BuildOptions::default();
        o.n_threads = 1;
        o
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn observed_import_uses_actual_directory_order_and_each_archive_once() {
    let c = Case::new();
    let opts = c.options();
    c.add("fixture.zip", "z.zip");
    c.add("headways.zip", "a.zip");
    let dir = c.source();
    fs::write(dir.join("ignore.ZIP"), b"ignored").unwrap();
    fs::write(dir.join("unused.tif"), b"ignored").unwrap();
    let inputs = k::BuildInputs::from_dir(&dir, &opts).unwrap();
    let mut files = vec![dir.join("map.pbf")];
    files.extend(k::gtfs_files_in_dir(&dir).unwrap());
    assert_eq!(files.len(), 3);
    assert!(inputs.paths().eq(files.iter().map(PathBuf::as_path)));
    let mut seen = Vec::new();
    let net = inputs
        .build_observed(|path, bytes| {
            assert_eq!(fs::read(path).unwrap(), bytes);
            seen.push(path.to_owned());
        })
        .unwrap();
    assert_eq!(seen, files);
    let feeds = files[1..]
        .iter()
        .map(|p| fs::read(p).unwrap())
        .collect::<Vec<_>>();
    let ordered = files[1..]
        .iter()
        .zip(&feeds)
        .map(|(p, bytes)| (p.file_name().unwrap().to_str().unwrap(), bytes.as_slice()))
        .collect::<Vec<_>>();
    let independent = k::build_from_bytes(&fs::read(&files[0]).unwrap(), &ordered, &opts).unwrap();
    assert_eq!(net.to_bytes(), independent.to_bytes());
    assert_eq!(net.graph_format(), k::Network::CURRENT_FORMAT);
    assert_eq!(
        net.to_bytes(),
        k::build_from_dir(&dir, &opts).unwrap().to_bytes()
    );
    assert!(net.note(k::BuildInputs::CACHE_NOTE).is_none());
}

#[test]
fn active_raster_is_observed_only_after_validation() {
    let c = Case::new();
    let dir = c.source();
    let mut opts = c.options();
    opts.elevation = k::Elevation::Tobler;
    let inputs = || k::BuildInputs::from_dir(&dir, &opts);
    assert_eq!(inputs().unwrap().paths().count(), 1);
    fs::write(dir.join("terrain.tiff"), b"not a raster").unwrap();
    assert!(inputs().is_err());
    fs::rename(dir.join("terrain.tiff"), dir.join("terrain.tif")).unwrap();
    let spec = inputs().unwrap();
    let mut names = Vec::new();
    assert!(
        spec.build_observed(|p, _| names.push(p.to_owned()))
            .is_err()
    );
    assert_eq!(names, [dir.join("map.pbf"), dir.join("terrain.tif")]);
    fs::write(dir.join("terrain.prj"), b"other").unwrap();
    assert!(inputs().is_err());
    fs::remove_file(dir.join("terrain.prj")).unwrap();
    fs::write(dir.join("extra.tif"), b"extra").unwrap();
    assert!(inputs().is_err());
    let inactive = k::BuildInputs::from_dir(&dir, &c.options()).unwrap();
    assert_eq!(inactive.paths().count(), 1);
}

#[test]
fn import_identity_binds_every_setting_and_format() {
    let c = Case::new();
    let mut opts = c.options();
    let mut keys = std::collections::BTreeSet::new();
    let mut check = |o: &k::BuildOptions| {
        let params = k::BuildInputs::from_dir(c.source(), o)
            .unwrap()
            .import_parameters();
        assert_eq!(&params[..4], &k::Network::CURRENT_FORMAT.to_le_bytes());
        assert!(keys.insert(params));
    };
    check(&opts);
    opts.n_threads = 2;
    check(&opts);
    opts.pedestrian_boundaries = true;
    check(&opts);
    opts.profile = k::AccessProfile::StepFree;
    check(&opts);
    opts.profile = k::AccessProfile::Wheelchair;
    check(&opts);
    opts.ignore_gtfs_errors = true;
    check(&opts);
    opts.elevation = k::Elevation::Tobler;
    check(&opts);
    opts.elevation = k::Elevation::Minetti;
    check(&opts);
}
