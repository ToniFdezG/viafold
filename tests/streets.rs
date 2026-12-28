//! Differential street checks. Native point tuples are (latitude, longitude).
use viafold::kernel::{
    self as k, CarSpeeds, LtsChange, LtsLine, Mode, Network, RouteParams, Scenario, SpeedPolygon,
    StreetEngine, StreetMatrix,
};

type Point = (f64, f64);
const A: Point = (38.900, -77.050);
const B: Point = (38.910, -77.030);

fn network() -> Network {
    k::build_from_bytes(
        include_bytes!("fixtures/junction.osm.pbf"),
        &[],
        &Default::default(),
    )
    .unwrap()
}

fn axis() -> Vec<Point> {
    let mut points = vec![A, B, A, (0., 0.)];
    for i in 0..43 {
        points.push((
            A.0 + f64::from((i * 37) % 95) / 10000.,
            A.1 + f64::from((i * 13) % 195) / 10000.,
        ));
    }
    points
}

fn table(net: &Network, mode: Mode, points: &[Point], params: &RouteParams) -> StreetMatrix {
    k::street_travel_time_matrix(net, points, points, mode, params).unwrap()
}

#[test]
fn hierarchy_matches_full_search_after_speed_changes_eviction_and_reload() {
    let net = network();
    let pts = axis();
    for mode in [Mode::Walk, Mode::Car, Mode::Bicycle] {
        let mut p = RouteParams::default();
        p.n_threads = 2;
        p.max_trip_duration = 240;
        for (i, speed) in [3.6, 4.7, 1.3, 9., 5.2, 3.6].into_iter().enumerate() {
            if mode == Mode::Car && i != 0 {
                continue;
            }
            p.engine = StreetEngine::Search;
            p.walk_speed = speed;
            p.bike_speed = speed * 3.;
            let search = table(&net, mode, &pts, &p);
            assert!(search.get(0, 1).is_some());
            assert_eq!(search.row(0), search.row(2));
            assert!(search.row(3).iter().all(Option::is_none));
            p.engine = StreetEngine::Hierarchy;
            let fast = table(&net, mode, &pts, &p);
            assert_eq!(search.as_slice(), fast.as_slice(), "{mode:?} at {speed}");
            p.engine = StreetEngine::Auto;
            assert_eq!(search.as_slice(), table(&net, mode, &pts, &p).as_slice());
        }
        let loaded = Network::from_bytes(&net.to_bytes()).unwrap();
        p.engine = StreetEngine::Hierarchy;
        assert_eq!(
            table(&net, mode, &pts, &p).as_slice(),
            table(&loaded, mode, &pts, &p).as_slice()
        );
        p.cancel.cancel();
        assert!(matches!(
            k::street_travel_time_matrix(&net, &pts, &pts, mode, &p),
            Err(k::RouteError::Cancelled)
        ));
    }
}

#[test]
fn polygon_and_way_controls_are_isolated_and_obey_priority() {
    let net = network();
    let edges = k::street_edges(&net);
    assert!(!edges.is_empty());
    let ways = (0..edges.len())
        .filter(|&i| edges.car(i))
        .map(|i| edges.osm_id(i))
        .collect::<std::collections::BTreeSet<_>>();
    assert!(!ways.is_empty());
    let pts = axis();
    let mut p = RouteParams::default();
    p.engine = StreetEngine::Search;
    p.n_threads = 1;
    let before = table(&net, Mode::Car, &pts, &p);
    p.scenario.car_speeds = CarSpeeds::ScaleByWay(ways.iter().map(|&id| (id, 0.5)).collect());
    let slower = table(&net, Mode::Car, &pts, &p);
    assert!(slower.get(0, 1).unwrap() > before.get(0, 1).unwrap());
    // Each edge meets two polygons. The one of higher priority must win.
    let shell = vec![
        [-77.07, 38.88],
        [-77.02, 38.88],
        [-77.02, 38.93],
        [-77.07, 38.93],
        [-77.07, 38.88],
    ];
    let same = SpeedPolygon::new(vec![vec![shell.clone()]], 1., 1.);
    let slow = SpeedPolygon::new(vec![vec![shell]], 0.5, 2.);
    for pair in [[slow.clone(), same.clone()], [same, slow]] {
        p.scenario.car_speeds = CarSpeeds::ByPolygon(pair.to_vec());
        assert_eq!(
            table(&net, Mode::Car, &pts, &p).as_slice(),
            slower.as_slice()
        );
    }
    p.scenario.car_speeds = CarSpeeds::KmhByWay(ways.iter().map(|&id| (id, 4.)).collect());
    assert!(table(&net, Mode::Car, &pts, &p).get(0, 1).unwrap() > slower.get(0, 1).unwrap());
    p.scenario = Scenario::default();
    assert_eq!(
        table(&net, Mode::Car, &pts, &p).as_slice(),
        before.as_slice()
    );
    let normal = table(&net, Mode::Bicycle, &pts, &p);
    p.scenario.lts = LtsChange::ByLine(vec![LtsLine::new(vec![[A.1, A.0], [B.1, B.0]], 4)]);
    let stressed = table(&net, Mode::Bicycle, &pts, &p);
    p.scenario.lts = LtsChange::ByWay(ways.iter().map(|&id| (id, 4)).collect());
    let stressed_ways = table(&net, Mode::Bicycle, &pts, &p);
    assert_ne!(normal.as_slice(), stressed_ways.as_slice());
    assert_eq!(stressed.as_slice(), stressed_ways.as_slice());
    p.scenario = Scenario::default();
    assert_eq!(
        table(&net, Mode::Bicycle, &pts, &p).as_slice(),
        normal.as_slice()
    );
}

#[test]
fn wheelchair_obstacles_change_pedestrian_access_only() {
    let load = |profile| {
        let mut opts = k::BuildOptions::default();
        opts.profile = profile;
        let net =
            k::build_from_bytes(include_bytes!("fixtures/barriers.osm.pbf"), &[], &opts).unwrap();
        let restored = Network::from_bytes(&net.to_bytes()).unwrap();
        assert_eq!(restored.access_profile(), profile);
        restored
    };
    let ordinary = load(k::AccessProfile::Standard);
    for profile in [k::AccessProfile::StepFree, k::AccessProfile::Wheelchair] {
        let net = load(profile);
        for y in [1, 5, 7, 9] {
            let lat = 38.900 + f64::from(y) * 0.001;
            let points = [(lat, -77.046), (lat, -77.034)];
            let mut p = RouteParams::default();
            p.n_threads = 1;
            p.walk_speed = 3.6;
            for mode in [Mode::Walk, Mode::Car, Mode::Bicycle] {
                p.engine = StreetEngine::Search;
                let standard = table(&ordinary, mode, &points, &p);
                let walk = table(&net, mode, &points, &p);
                if mode == Mode::Walk {
                    assert!(
                        walk.get(0, 1).unwrap() > standard.get(0, 1).unwrap(),
                        "row {y}"
                    );
                    assert!(
                        walk.get(1, 0).unwrap() > standard.get(1, 0).unwrap(),
                        "row {y}"
                    );
                } else {
                    assert_eq!(standard.as_slice(), walk.as_slice(), "{mode:?} at {y}");
                }
                p.engine = StreetEngine::Hierarchy;
                assert_eq!(walk.as_slice(), table(&net, mode, &points, &p).as_slice());
            }
        }
    }
}

#[test]
fn compiled_way_attributes_match_the_reference_for_each_street_mode() {
    let points = axis();
    for pbf in [
        &include_bytes!("fixtures/grid.osm.pbf")[..],
        &include_bytes!("fixtures/junction.osm.pbf")[..],
        &include_bytes!("fixtures/barriers.osm.pbf")[..],
    ] {
        let reference = peabiru_core::build_from_bytes(pbf, &[], &Default::default()).unwrap();
        let mut single = k::BuildOptions::default();
        single.n_threads = 1;
        let net = k::build_from_bytes(pbf, &[], &single).unwrap();
        let parallel = k::build_from_bytes(pbf, &[], &Default::default()).unwrap();
        assert_eq!(net.to_bytes(), parallel.to_bytes());
        for (mode, other) in [
            (Mode::Walk, peabiru_core::Mode::Walk),
            (Mode::Bicycle, peabiru_core::Mode::Bicycle),
            (Mode::Car, peabiru_core::Mode::Car),
        ] {
            let mut p = RouteParams::default();
            p.n_threads = 1;
            p.engine = StreetEngine::Search;
            let mut r = peabiru_core::RouteParams::default();
            r.n_threads = 1;
            r.engine = peabiru_core::StreetEngine::Search;
            let expected =
                peabiru_core::street_travel_time_matrix(&reference, &points, &points, other, &r)
                    .unwrap();
            let actual = table(&net, mode, &points, &p);
            assert_eq!(actual.as_slice(), expected.as_slice(), "{mode:?}");
        }
    }
}
