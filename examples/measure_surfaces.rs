//! Measure a street or transit surface, including repeated origins and percentiles.
//! Read a single JSON request on stdin. Keep verification outside each query timer.
#[path = "../src/fingerprint.rs"]
mod fingerprint;

use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::time::Instant;
use viafold::Engine;
use viafold_kernel as k;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Walk,
    Bicycle,
    Car,
    Transit,
}

impl Mode {
    fn street(&self) -> Option<k::Mode> {
        match self {
            Self::Walk => Some(k::Mode::Walk),
            Self::Bicycle => Some(k::Mode::Bicycle),
            Self::Car => Some(k::Mode::Car),
            Self::Transit => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    date: u32,
    at_s: i32,
    places: Vec<[f64; 2]>,
    threads: usize,
    zoom: i32,
    mode: Mode,
    passes: usize,
}

impl Request {
    fn read() -> Result<Self> {
        let mut data = Vec::new();
        io::stdin().lock().take(65_537).read_to_end(&mut data)?;
        if data.len() > 65_536 {
            return Err("expected at most 64 KiB of input".into());
        }
        let query: Self = serde_json::from_slice(&data).map_err(|_| "invalid surface request")?;
        if !(1..=64).contains(&query.passes)
            || !(1..=64).contains(&query.threads)
            || !(1..=64).contains(&query.places.len())
        {
            return Err("expected 1 to 64 passes, threads and origins".into());
        }
        if query
            .places
            .iter()
            .any(|[x, y]| x.abs() > 180.0 || y.abs() > 90.0)
        {
            return Err("invalid longitude or latitude".into());
        }
        Ok(query)
    }
}

/// Compare the grid and the full sequence of minutes, including missing cells.
#[derive(PartialEq)]
struct Answer {
    digest: String,
    reached: usize,
    zeros: usize,
}

fn inspect(surface: &k::TravelTimeSurface) -> Answer {
    let grid = surface.grid();
    let mut digest = Sha256::new();
    for field in [
        grid.zoom(),
        grid.west(),
        grid.north(),
        grid.width(),
        grid.height(),
    ] {
        digest.update(field.to_le_bytes());
    }
    let mut reached = 0;
    let mut zeros = 0;
    let mut buffer = [0u8; 4096];
    for origin in 0..surface.n_origins() {
        for (index, percentile) in surface.percentiles().iter().enumerate() {
            digest.update(percentile.to_le_bytes());
            let minutes = surface.minutes(origin, index);
            assert_eq!(minutes.len(), grid.n_cells());
            if index > 0 && surface.percentiles()[index - 1] == *percentile {
                assert_eq!(minutes, surface.minutes(origin, index - 1));
            }
            for chunk in minutes.chunks(1024) {
                for (bytes, &value) in buffer.chunks_exact_mut(4).zip(chunk) {
                    reached += usize::from(value != i32::MAX);
                    zeros += usize::from(value == 0);
                    bytes.copy_from_slice(&value.to_le_bytes());
                }
                digest.update(&buffer[..4 * chunk.len()]);
            }
        }
    }
    Answer {
        digest: fingerprint::hex(digest.finalize().into()),
        reached,
        zeros,
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or("expected GRAPH")?;
    if args.next().is_some() {
        return Err("expected GRAPH".into());
    }
    let request = Request::read()?;
    let origins: Vec<_> = request.places.iter().map(|[x, y]| (*y, *x)).collect();
    let mut transit = k::TransitParams::default();
    transit.date = request.date;
    transit.departure_time = request.at_s;
    transit.n_threads = request.threads;
    transit.time_window = 2;
    transit.draws_per_minute = 2;
    transit.max_rides = 3;
    transit.seed = Some(91);
    transit.percentiles = vec![90, 10, 50, 50, 75];
    transit.max_walk_time = 20;
    transit.max_trip_duration = 120;
    transit.walk_speed = 4.5;
    let mut street = k::RouteParams::default();
    street.walk_speed = transit.walk_speed;
    street.n_threads = request.threads;
    street.max_trip_duration = transit.max_walk_time;
    let start = Instant::now();
    let engine = Engine::load(path).map_err(|_| "cannot load graph")?;
    let load_ms = start.elapsed().as_secs_f64() * 1000.0;
    let graph = engine.network();
    let zoom = request.zoom;
    let grid = k::WebMercatorGrid::for_network(graph, zoom)?;
    if grid.n_cells() > (512 << 20) / origins.len() / transit.percentiles.len() / size_of::<i32>() {
        return Err("example limits the output buffer to 512 MiB".into());
    }

    let mut times = Vec::with_capacity(request.passes);
    let mut answer = None;
    for _ in 0..request.passes {
        let start = Instant::now();
        let surface = match request.mode.street() {
            Some(mode) => k::street_travel_time_surface(
                graph,
                &origins,
                mode,
                &street,
                &transit.percentiles,
                zoom,
            ),
            None => k::transit_travel_time_surface(graph, &origins, &transit, zoom),
        }?;
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(surface.grid(), &grid);
        assert_eq!(surface.n_origins(), origins.len());
        assert_eq!(surface.percentiles(), &[10, 50, 50, 75, 90]);
        let current = inspect(&surface);
        if answer.as_ref().is_some_and(|first| first != &current) {
            return Err("surface changed between passes".into());
        }
        answer = Some(current);
    }
    let result = answer.ok_or("missing first surface")?;
    println!(
        "{}",
        json!({
            "cells": grid.n_cells(), "load_ms": load_ms, "times_ms": times,
            "digest": result.digest, "reached": result.reached, "zeros": result.zeros
        })
    );
    Ok(())
}
