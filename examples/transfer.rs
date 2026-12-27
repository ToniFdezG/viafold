//! Run with cargo run --locked --example transfer -- demo.viafold.
use viafold::{Coordinate, Engine, Limits, MatrixRequest, RouteRequest, TravelMode};

fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("Pass a .viafold graph")?;
    let network = Engine::load(path)?;
    let limits = Limits {
        walk_minutes: 5,
        trip_minutes: 60,
        rides: 2,
        ..Default::default()
    };
    let origin = Coordinate::new(-77.05, 38.9);
    let transfer = Coordinate::new(-77.04, 38.905);
    let destination = Coordinate::new(-77.03, 38.91);
    let matrix = MatrixRequest {
        mode: TravelMode::Transit,
        date: 20260715,
        departures_s: vec![28500, 28800],
        origins: vec![origin],
        destinations: vec![transfer, destination],
        limits: limits.clone(),
        sampling: Default::default(),
        cell_budget: 1024,
    };
    network.matrix(&matrix, |row| {
        println!("{:?}", row.minutes);
        Ok(())
    })?;
    let query = RouteRequest {
        mode: TravelMode::Transit,
        date: 20260715,
        at_s: 30601,
        arrive_by: true,
        origin,
        destination,
        limits,
        policy: Default::default(),
        allow_estimates: false,
    };
    if let Some(trip) = network.route(&query)? {
        println!("{} {} {}", trip.departure_s, trip.arrival_s, trip.estimated);
    }
    Ok(())
}
