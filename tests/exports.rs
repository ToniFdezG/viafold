//! Public CSV export, including errors that must precede any file write.
use std::{fs, path::PathBuf};
use viafold::kernel::{self as k, CsvOutput};

const A: (f64, f64) = (38.900, -77.050);
const X: (f64, f64) = (38.905, -77.040);
const B: (f64, f64) = (38.910, -77.030);

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("viafold-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn dir(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn network() -> k::Network {
    k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("city.zip", include_bytes!("fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap()
}

fn query() -> k::TransitParams {
    let mut p = k::TransitParams::default();
    p.date = 20260715;
    p.departure_time = 28500;
    p.time_window = 1;
    p.max_walk_time = 5;
    p.max_trip_duration = 60;
    p.draws_per_minute = 1;
    p.max_rides = 2;
    p.n_threads = 1;
    p.seed = Some(1729);
    p
}

#[test]
fn export_rejects_bad_dimensions_and_colliding_names_before_writing() {
    let tmp = Folder::new("dimensions");
    for id in ["a/b", r"a\b", "\0"] {
        assert!(CsvOutput::new(tmp.dir(), &[id.into()], &[], 2).is_err());
    }
    let ids = ["a".into(), "a".into()];
    assert!(CsvOutput::new(tmp.dir(), &ids, &[], 2).is_err());
    let net = network();
    let cases = ["X".into(), "x".into()];
    assert!(CsvOutput::new(tmp.dir(), &cases, &[], 2).is_err());
    let ids = ["a".into()];
    let out = CsvOutput::new(tmp.dir(), &ids, &ids, 2).unwrap();
    let street =
        k::street_travel_time_matrix(&net, &[A], &[X], k::Mode::Walk, &Default::default()).unwrap();
    assert!(out.write_street_matrix(usize::MAX, &street, &[50]).is_err());
    assert!(out.write_street_matrix(0, &street, &[]).is_err());
    let transit = k::transit_travel_time_matrix(&net, &[A], &[X, B], &query()).unwrap();
    assert!(out.write_transit_matrix(0, &transit).is_err());
    let expanded = k::expanded_travel_time_matrix(&net, &[A], &[X, B], &query()).unwrap();
    assert!(out.write_expanded(0, &expanded, true).is_err());
    let weights = [vec![3., 5.]];
    let places = k::Destinations::new(&[X, B], &weights);
    let scores =
        k::transit_accessibility(&net, &[A], &places, &query(), &Default::default()).unwrap();
    assert!(out.write_accessibility(0, &scores, &[]).is_err());
    let pairs = [("a_to_b".into(), "c".into()), ("a".into(), "b_to_c".into())];
    let coords = [(A, B), (A, X)];
    assert!(
        k::write_trip_options_csv(tmp.dir(), &pairs, &coords, &[vec![], vec![]], true, false)
            .is_err()
    );
    assert!(k::write_itineraries_csv(tmp.dir(), &pairs, &coords, &[], true, false).is_err());
    assert!(
        k::write_itineraries_csv(tmp.dir(), &pairs, &coords, &[vec![], vec![]], true, false)
            .is_err()
    );
    assert_eq!(fs::read_dir(tmp.dir()).unwrap().count(), 0);
}

#[test]
fn csv_preserves_quoted_fields_minutes_paths_and_partial_chunks() {
    let tmp = Folder::new("tables");
    let net = network();
    let origins = ["off".into(), "city,1".into(), "Ω".into()];
    let ids = ["name\"x".into(), "b\nc".into()];
    let out = CsvOutput::new(tmp.dir(), &origins, &ids, 2).unwrap();
    assert_eq!(out.origin_chunks(1).next(), Some(0..3));
    let street = k::street_travel_time_matrix(
        &net,
        &[(0., 0.), A, X],
        &[X, B],
        k::Mode::Walk,
        &Default::default(),
    )
    .unwrap();
    out.write_street_matrix(0, &street, &[10, 90]).unwrap();
    assert!(!tmp.0.join("from_off.csv").exists());
    let csv = tmp.read("from_city,1.csv");
    assert!(csv.contains("travel_time_p10,travel_time_p90"));
    assert!(csv.contains("\"city,1\",\"name\"\"x\""));
    assert!(tmp.read("from_Ω.csv").contains("Ω,\"b\nc\""));
    let p = query();
    let transit = k::transit_travel_time_matrix(&net, &[A], &[X, B], &p).unwrap();
    out.write_transit_matrix(1, &transit).unwrap();
    let csv = tmp.read("from_city,1.csv");
    assert_eq!(
        csv,
        "from_id,to_id,travel_time_p50\n\"city,1\",\"name\"\"x\",15\n\"city,1\",\"b\nc\",35\n"
    );
    let expanded = k::expanded_travel_time_matrix(&net, &[A], &[X, B], &p).unwrap();
    for breakdown in [false, true] {
        out.write_expanded(1, &expanded, breakdown).unwrap();
        let data = tmp.read("from_city,1.csv");
        assert!(data.contains("07:55:00,1,"));
        assert!(data.contains("R1|R2"));
        assert!(data.contains(",35.0\n"));
        assert_eq!(data.contains("access_time"), breakdown);
    }
    let weights = [vec![2.5, 6.]];
    let places = k::Destinations::new(&[X, B], &weights);
    let scores = k::transit_accessibility(&net, &[A], &places, &p, &Default::default()).unwrap();
    out.write_accessibility(1, &scores, &["schools,parks".into()])
        .unwrap();
    assert!(
        tmp.read("from_city,1.csv")
            .contains("\"schools,parks\",50,30,2.5")
    );
    let missing = tmp.0.join("missing");
    let invalid = CsvOutput::new(missing.to_str().unwrap(), &origins, &ids, 1).unwrap();
    assert!(invalid.write_street_matrix(0, &street, &[50]).is_err());
}

#[test]
fn detailed_csv_exports_keep_route_evidence_and_optional_geometry() {
    let tmp = Folder::new("details");
    let net = network();
    let pairs = [("a".into(), "b".into())];
    let points = [(A, B)];
    let mut p = k::TripOptionsParams::default();
    p.date = 20260715;
    p.departure_time = 28500;
    p.time_window = 1;
    p.transit_modes = vec![k::TransitMode::Bus];
    p.max_walk_time = 5;
    p.osm_link_ids = true;
    let opts = k::trip_options(&net, &[A], &[B], &p).unwrap();
    assert_eq!(opts[0].len(), 1);
    let paths: Vec<Vec<_>> = opts
        .iter()
        .map(|pair| {
            pair.iter()
                .map(|option| option.itinerary.clone().unwrap())
                .collect()
        })
        .collect();
    for drop_geo in [false, true] {
        k::write_itineraries_csv(tmp.dir(), &pairs, &points, &paths, drop_geo, true).unwrap();
        let rows = tmp.read("from_a_to_b.csv");
        assert_eq!(rows.lines().count(), 5);
        assert!(rows.contains("2,BUS,10.0,5.0,1028,R1,[],[],city:A,city:X"));
        assert!(rows.contains("3,BUS,15.0,5.0,1028,R2,[],[],city:X,city:B"));
        assert!(rows.contains("4,WALK,0.0,0.0,0,,[11],[219],,"));
        assert!(
            rows.lines()
                .skip(1)
                .all(|row| row.contains(",1,07:55:00,35.0,2229,"))
        );
        assert_eq!(rows.contains("LINESTRING"), !drop_geo);
        k::write_trip_options_csv(tmp.dir(), &pairs, &points, &opts, drop_geo, true).unwrap();
        let csv = tmp.read("from_a_to_b.csv");
        assert!(csv.contains("R1") && csv.contains("R2"));
        assert_eq!(csv.contains("LINESTRING"), !drop_geo);
        assert!(csv.contains("08:30:01"));
    }
}
