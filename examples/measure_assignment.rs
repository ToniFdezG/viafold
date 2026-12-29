//! Time one assignment with its output sink. Compare all serialized
//! records, including feed identifiers, vehicle loads and summary.
#[path = "../src/fingerprint.rs"]
mod fingerprint;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Instant;
use viafold::{AssignmentRequest, Engine, kernel};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "expected GRAPH REQUEST [CELL_BUDGET]";
    let path = args.next().ok_or(usage)?;
    let input = args.next().ok_or(usage)?;
    let mut request: AssignmentRequest = serde_json::from_slice(&std::fs::read(input)?)?;
    if let Some(budget) = args.next() {
        request.query.cell_budget = budget.to_str().ok_or(usage)?.parse()?;
    }
    if args.next().is_some() {
        return Err(usage.into());
    }
    let start = Instant::now();
    let engine = Engine::new(kernel::Network::load(path)?)?;
    let load_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    let mut digest = Sha256::new();
    let mut rows = 0u64;
    let mut line = Vec::new();
    engine.assign(&request, |row| {
        line.clear();
        serde_json::to_writer(&mut line, &row).map_err(|e| e.to_string())?;
        digest.update(&line);
        digest.update(b"\n");
        rows += 1;
        Ok(())
    })?;
    let assign_ms = start.elapsed().as_secs_f64() * 1000.;
    println!(
        "{}",
        json!({
            "records":request.demand.len(), "cell_budget":request.query.cell_budget,
            "rows":rows, "digest":fingerprint::hex(digest.finalize().into()), "load_ms":load_ms, "assign_ms":assign_ms
        })
    );
    Ok(())
}
