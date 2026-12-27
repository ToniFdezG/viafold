//! Make a small north-up GeoTIFF in memory, without a raster dependency.
//! Pixel values form a plane rising from west to east, in metres.
use viafold::kernel::{self as k, Elevation, Mode, Network, StreetEngine};
const PBF: &[u8] = include_bytes!("fixtures/grid.osm.pbf");
const POINTS: &[(f64, f64)] = &[(38.90, -77.05), (38.905, -77.04), (38.91, -77.03)];

fn raster(crs: u16, compression: u32) -> Vec<u8> {
    const WIDTH: u32 = 128;
    let mut samples = Vec::new();
    for _ in 0..WIDTH {
        let start = samples.len();
        for col in 0..WIDTH {
            let height = (2 * col) as i16 - 60;
            samples.extend(height.to_le_bytes());
        }
        // PackBits literal runs of 128 bytes.
        if compression == 32773 {
            samples.insert(start, 127);
            samples.insert(start + 129, 127);
        }
    }
    let geo = match crs {
        3857 => {
            let r = 6_378_137.;
            let lon = POINTS[1].1.to_radians();
            let lat = POINTS[1].0.to_radians();
            let x = r * lon;
            let y = r * lat.tan().asinh();
            (1, 3072, 32., x - 2048., y + 2048.)
        }
        _ => (2, 2048, 0.00025, -77.056, 38.921),
    };
    let (model, key, size, x, y) = geo;
    let keys: [u16; 16] = [1, 1, 0, 3, 1024, 0, 1, model, 1025, 0, 1, 1, key, 0, 1, crs];
    let entries: u16 = 14;
    let scale = 8 + 2 + 12 * u32::from(entries) + 4;
    let tie = scale + 24;
    let directory = tie + 48;
    let start = directory + 32;
    let tags: [(u16, u16, u32, u32); 14] = [
        (256, 4, 1, WIDTH),
        (257, 4, 1, WIDTH),
        (258, 3, 1, 16),
        (259, 3, 1, compression),
        (262, 3, 1, 1),
        (273, 4, 1, start),
        (277, 3, 1, 1),
        (278, 4, 1, WIDTH),
        (279, 4, 1, samples.len() as u32),
        (284, 3, 1, 1),
        (339, 3, 1, 2),
        (33550, 12, 3, scale),
        (33922, 12, 6, tie),
        (34735, 3, keys.len() as u32, directory),
    ];
    let mut b = b"II*\x00\x08\x00\x00\x00".to_vec();
    b.extend(entries.to_le_bytes());
    for (tag, ty, count, value) in tags {
        b.extend(tag.to_le_bytes());
        b.extend(ty.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(value.to_le_bytes());
    }
    b.extend(0u32.to_le_bytes());
    for number in [size, size, 0., 0., 0., 0., x, y, 0.] {
        b.extend(number.to_le_bytes());
    }
    for key in keys {
        b.extend(key.to_le_bytes());
    }
    assert_eq!(b.len(), start as usize);
    b.extend(samples);
    b
}

fn build(raster: &[u8], model: Elevation) -> Result<Network, k::NetworkError> {
    let mut o = k::BuildOptions::default();
    o.elevation = model;
    o.n_threads = 1;
    k::build_from_bytes_with_elevation(PBF, &[], raster, &o)
}

fn matrix(net: &Network, mode: Mode, engine: StreetEngine) -> Vec<Option<u32>> {
    let mut p = k::RouteParams::default();
    p.engine = engine;
    p.n_threads = 1;
    p.bike_speed = 8.;
    k::street_travel_time_matrix(net, POINTS, POINTS, mode, &p)
        .unwrap()
        .as_slice()
        .to_vec()
}

#[test]
fn directional_slope_cost_survives_compression_hierarchy_and_reload() {
    let flat = build(b"ignore", Elevation::None).unwrap();
    assert!(Elevation::from_name("UNKNOWN").is_none());
    for code in [4326, 3857] {
        let raw = raster(code, 1);
        let packed = raster(code, 32773);
        for model in [Elevation::Minetti, Elevation::Tobler] {
            assert_eq!(Elevation::from_name(model.name()), Some(model));
            let net = build(&raw, model).unwrap();
            let copy = build(&packed, model).unwrap();
            let restored = Network::from_bytes(&net.to_bytes()).unwrap();
            assert_eq!(restored.street().elevation(), model);
            for mode in [Mode::Walk, Mode::Bicycle, Mode::Car] {
                let t = matrix(&net, mode, StreetEngine::Search);
                let baseline = matrix(&flat, mode, StreetEngine::Search);
                assert_eq!(t, matrix(&copy, mode, StreetEngine::Search));
                assert_eq!(t, matrix(&restored, mode, StreetEngine::Hierarchy));
                if mode == Mode::Car {
                    assert_eq!(t, baseline);
                } else {
                    assert!(t[2].unwrap() > t[6].unwrap(), "{model:?} {mode:?} {t:?}");
                    assert!(t[2].unwrap() > baseline[2].unwrap());
                }
            }
        }
    }
}

#[test]
fn invalid_georeferencing_compression_and_partial_strips_fail_explicitly() {
    let model = Elevation::Tobler;
    let good = raster(4326, 1);
    for end in [0, 1, 8, 50, 175, good.len() - 1] {
        assert!(build(&good[..end], model).is_err(), "cut at {end}");
    }
    assert!(build(&raster(65530, 1), model).is_err());
    assert!(build(&raster(4326, 99), model).is_err());
    let mut bad = good;
    // The pixel-width double in the ModelPixelScaleTag.
    bad[182..190].copy_from_slice(&f64::NAN.to_le_bytes());
    assert!(build(&bad, model).is_err());
}
