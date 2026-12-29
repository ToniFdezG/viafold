//! Measure independent and batched calls in separate processes.
//! Driven by scripts/compare_kernels.py.
#[path = "../src/fingerprint.rs"]
mod fingerprint;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;
use viafold_kernel as kernel;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workload {
    date: u32,
    departures_s: Vec<i32>,
    // Public coordinates are longitude first. The kernel expects latitude first.
    points: Vec<[f64; 2]>,
    threads: usize,
    walk_minutes: Option<i32>,
    trip_minutes: Option<i32>,
    walk_kmh: Option<f64>,
    time_window: Option<i32>,
    draws_per_minute: Option<i32>,
    percentiles: Option<Vec<i32>>,
    fare: Option<Fare>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fare {
    per_boarding: f64,
    limit: f64,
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

fn params(w: &Workload, net: &kernel::Network) -> Result<kernel::TransitParams> {
    let mut p = kernel::TransitParams::default();
    p.date = w.date;
    p.departure_time = w.departures_s[0];
    p.time_window = w.time_window.unwrap_or(1);
    p.draws_per_minute = w.draws_per_minute.unwrap_or(1);
    p.percentiles = w.percentiles.clone().unwrap_or_else(|| vec![50]);
    if let Some(fare) = &w.fare {
        if fare.per_boarding < 0. {
            return Err("negative boarding price".into());
        }
        let mut policy = kernel::setup_fare_structure(net, fare.per_boarding, "GENERIC")?;
        policy.max_discounted_transfers = 0.;
        p.fare_structure = Some(std::sync::Arc::new(policy));
        p.max_fare = fare.limit;
    }
    p.max_walk_time = w.walk_minutes.unwrap_or(20);
    p.max_trip_duration = w.trip_minutes.unwrap_or(120);
    p.max_rides = 3;
    p.walk_speed = w.walk_kmh.unwrap_or(3.6);
    p.seed = Some(1729);
    p.n_threads = w.threads;
    p.validate()?;
    Ok(p)
}

#[derive(Default)]
struct Samples {
    times: Vec<f64>,
    cells: u64,
    reachable: u64,
    digest: Sha256,
}

impl Samples {
    fn record(
        &mut self,
        start: Instant,
        matrix: &kernel::TransitMatrix,
        expected: &[i32],
    ) -> Result<()> {
        self.times.push(start.elapsed().as_secs_f64());
        if matrix.percentiles() != expected {
            return Err("wrong order or number of percentiles".into());
        }
        let values = matrix.as_slice();
        self.cells += values.len() as u64;
        for cell in values {
            self.digest.update([u8::from(cell.is_some())]);
            self.digest.update(cell.unwrap_or_default().to_le_bytes());
            self.reachable += u64::from(cell.is_some());
        }
        Ok(())
    }
}

fn search(engine: &str, graph: &Path, w: Workload) -> Result<()> {
    let points: Vec<_> = w.points.iter().map(|&[lon, lat]| (lat, lon)).collect();
    let mut samples = Samples::default();
    let load = Instant::now();
    let net = kernel::Network::load(graph)?;
    let load_s = load.elapsed().as_secs_f64();
    let mut p = params(&w, &net)?;
    let mut expected = p.percentiles.clone();
    expected.sort_unstable();
    match engine {
        "single" => {
            for &time in &w.departures_s {
                p.departure_time = time;
                let start = Instant::now();
                let matrix = kernel::transit_travel_time_matrix(&net, &points, &points, &p)?;
                samples.record(start, &matrix, &expected)?;
            }
        }
        "batch" => {
            // Attribute all preparation, including destination linking, to the first call.
            let mut start = Instant::now();
            let mut batch = kernel::TransitBatch::new(&net, &points, &points, &p)?.reuse_access();
            for &time in &w.departures_s {
                let matrix = batch.matrix(time, 0..points.len())?;
                samples.record(start, &matrix, &expected)?;
                drop(matrix);
                start = Instant::now();
            }
        }
        _ => return Err("unknown engine".into()),
    }
    if samples.cells
        != (points.len() as u64).pow(2) * w.departures_s.len() as u64 * expected.len() as u64
    {
        return Err("wrong number of output cells".into());
    }
    let report = json!({
        "load_s":load_s, "calls_s":samples.times, "cells":samples.cells,
        "reachable":samples.reachable, "digest":fingerprint::hex(samples.digest.finalize().into())
    });
    writeln!(io::stdout().lock(), "{report}")?;
    Ok(())
}

fn build(input: &Path, folder: &Path) -> Result<()> {
    // Refuse to reuse a directory. Only write inside a new benchmark folder.
    std::fs::create_dir(folder)?;
    let graph = folder.join("network");
    let start = Instant::now();
    let net = kernel::build_from_dir(input, &kernel::BuildOptions::default())?;
    let build_s = start.elapsed().as_secs_f64();
    let t = net.transit().ok_or("include a static GTFS feed")?;
    let start = Instant::now();
    net.save(&graph)?;
    let report = json!({
        "build_s":build_s, "save_s":start.elapsed().as_secs_f64(),
        "graph_bytes":graph.metadata()?.len(), "patterns":t.n_patterns(), "stops":t.n_stops(),
        "vertices":net.street().n_vertices(), "edges":net.street().n_edges(),
        "feeds":t.feed_reports().len()
    });
    writeln!(io::stdout().lock(), "{report}")?;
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
        Some("build") if engine == "shared" => build(data, folder),
        Some("search") => search(engine, &folder.join("network"), Workload::read(data)?),
        _ => Err("expected build or search".into()),
    }
}
