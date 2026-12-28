//! Measure one native router per process. Driven by scripts/compare_kernels.py.
//! Peabiru is a development dependency, never part of the production graph.
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workload {
    date: u32,
    departures_s: Vec<i32>,
    // Public coordinates are longitude first. Both kernels expect latitude first.
    points: Vec<[f64; 2]>,
    threads: usize,
}

impl Workload {
    fn read(path: &Path) -> Result<Self> {
        let w: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        if !(1..=64).contains(&w.threads)
            || !(1..=1440).contains(&w.departures_s.len())
            || w.departures_s.iter().any(|d| !(0..86_400).contains(d))
            || !(1..=4096).contains(&w.points.len())
            || w.points
                .iter()
                .any(|[lon, lat]| !(-180.0..=180.0).contains(lon) || !(-90.0..=90.0).contains(lat))
        {
            return Err("invalid workload size, clock, coordinates or worker count".into());
        }
        Ok(w)
    }
}

// Both native APIs use non-exhaustive parameter structs and different types.
macro_rules! params {
    ($lib:ident, $w:expr) => {{
        let mut p = $lib::TransitParams::default();
        p.date = $w.date;
        p.departure_time = $w.departures_s[0];
        p.time_window = 1;
        p.draws_per_minute = 1;
        p.percentiles = vec![50];
        p.max_walk_time = 20;
        p.max_trip_duration = 120;
        p.max_rides = 3;
        p.walk_speed = 3.6;
        p.seed = Some(1729);
        p.n_threads = $w.threads;
        p
    }};
}

#[derive(Default)]
struct Samples {
    times: Vec<f64>,
    cells: u64,
    reachable: u64,
    digest: Sha256,
}

impl Samples {
    fn record(&mut self, start: Instant, values: &[Option<u32>]) {
        self.times.push(start.elapsed().as_secs_f64());
        self.cells += values.len() as u64;
        for cell in values {
            self.digest.update([u8::from(cell.is_some())]);
            self.digest.update(cell.unwrap_or_default().to_le_bytes());
            self.reachable += u64::from(cell.is_some());
        }
    }
}

fn search(engine: &str, graph: &Path, w: Workload) -> Result<()> {
    let points: Vec<_> = w.points.iter().map(|&[lon, lat]| (lat, lon)).collect();
    let mut samples = Samples::default();
    let load = Instant::now();
    let load_s;
    macro_rules! independent {
        ($lib:ident) => {{
            let net = $lib::Network::load(graph)?;
            load_s = load.elapsed().as_secs_f64();
            let mut p = params!($lib, w);
            for &time in &w.departures_s {
                p.departure_time = time;
                let start = Instant::now();
                let matrix = $lib::transit_travel_time_matrix(&net, &points, &points, &p)?;
                samples.record(start, matrix.as_slice());
            }
        }};
    }
    match engine {
        "peabiru" => independent!(peabiru_core),
        "viafold" => independent!(viafold_kernel),
        "batch" => {
            let net = viafold_kernel::Network::load(graph)?;
            load_s = load.elapsed().as_secs_f64();
            let p = params!(viafold_kernel, w);
            // Attribute all preparation, including destination linking, to the first call.
            let mut start = Instant::now();
            let mut batch =
                viafold_kernel::TransitBatch::new(&net, &points, &points, &p)?.reuse_access();
            for &time in &w.departures_s {
                let matrix = batch.matrix(time, 0..points.len())?;
                samples.record(start, matrix.as_slice());
                drop(matrix);
                start = Instant::now();
            }
        }
        _ => return Err("unknown engine".into()),
    }
    if samples.cells != (points.len() as u64).pow(2) * w.departures_s.len() as u64 {
        return Err("wrong number of output cells".into());
    }
    let report = json!({
        "load_s":load_s, "calls_s":samples.times, "cells":samples.cells,
        "reachable":samples.reachable, "digest":format!("{:x}", samples.digest.finalize())
    });
    writeln!(io::stdout().lock(), "{report}")?;
    Ok(())
}

fn build(engine: &str, input: &Path, folder: &Path) -> Result<()> {
    // Refuse to reuse a directory. Only write inside a new benchmark folder.
    std::fs::create_dir(folder)?;
    let graph = folder.join("network");
    macro_rules! build_one {
        ($lib:ident) => {{
            let start = Instant::now();
            let net = $lib::build_from_dir(input, &$lib::BuildOptions::default())?;
            let build_s = start.elapsed().as_secs_f64();
            let t = net.transit().ok_or("include a static GTFS feed")?;
            let feeds: Vec<_> = t.feed_reports().iter().map(|report| report.file_name()).collect();
            let order = Sha256::digest(serde_json::to_vec(&feeds)?);
            let start = Instant::now();
            net.save(&graph)?;
            let report = json!({
                "build_s":build_s, "save_s":start.elapsed().as_secs_f64(),
                "graph_bytes":graph.metadata()?.len(), "patterns":t.n_patterns(), "stops":t.n_stops(),
                "vertices":net.street().n_vertices(), "edges":net.street().n_edges(),
                "feeds":feeds.len(), "order":format!("{order:x}")
            });
            writeln!(io::stdout().lock(), "{report}")?;
        }};
    }
    match engine {
        "peabiru" => build_one!(peabiru_core),
        "viafold" => build_one!(viafold_kernel),
        _ => return Err("unknown engine".into()),
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [action, engine, data, folder] = args.as_slice() else {
        return Err("use scripts/compare_kernels.py".into());
    };
    let engine = engine.to_str().ok_or("unknown engine")?;
    let data = Path::new(data);
    let folder = Path::new(folder);
    match action.to_str() {
        Some("build") => build(engine, data, folder),
        Some("search") => search(engine, &folder.join("network"), Workload::read(data)?),
        _ => Err("expected build or search".into()),
    }
}
