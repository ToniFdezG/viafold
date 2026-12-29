//! Time projection, route extraction and the first service study.
//! Compare the digest and row counts before interpreting the timings.
#[path = "../src/fingerprint.rs"]
mod fingerprint;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Instant;
use viafold_kernel as kernel;

fn value(digest: &mut Sha256, n: Option<f64>) {
    digest.update(n.map_or(u64::MAX, f64::to_bits).to_le_bytes());
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "expected GRAPH YYYYMMDD";
    let path = args.next().ok_or(usage)?;
    let date = args.next().ok_or(usage)?.to_str().ok_or(usage)?.parse()?;
    if args.next().is_some() {
        return Err(usage.into());
    }
    let graph = kernel::Network::load(path)?;
    let start = Instant::now();
    let patterns = kernel::transit_patterns(&graph, false)?;
    let patterns_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut digest = Sha256::new();
    for &d in &patterns.pattern_stops.shape_dist {
        value(&mut digest, d);
    }

    let start = Instant::now();
    let routes = kernel::transit_routes(&graph)?;
    let lines_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut points = 0;
    for i in 0..routes.len() {
        let path = routes.geometry(i);
        digest.update((path.len() as u64).to_le_bytes());
        for p in path {
            digest.update(p[0].to_le_bytes());
            digest.update(p[1].to_le_bytes());
        }
        points += path.len();
    }

    let start = Instant::now();
    let service = kernel::transit_supply(&graph, date, &Default::default())?;
    let first_ms = start.elapsed().as_secs_f64() * 1000.;
    for row in &service.rows {
        for d in [row.mean_distance_m, row.speed_kmh, row.vehicle_km] {
            value(&mut digest, d);
        }
    }
    println!(
        "{}",
        json!({
            "digest":fingerprint::hex(digest.finalize().into()),
            "groups":service.rows.len(), "patterns":routes.len(),
            "calls":patterns.pattern_stops.shape_dist.len(), "points":points,
            "patterns_ms":patterns_ms, "lines_ms":lines_ms, "first_ms":first_ms
        })
    );
    Ok(())
}
