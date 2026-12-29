//! Run with cargo run --locked --example paired_itineraries -- demo.viafold.
use viafold::Engine;
use viafold::kernel::{self, Criterion, Itinerary, TransitMode, TripOptionsParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("Pass the demo graph")?;
    let engine = Engine::load(path)?;
    let net = engine.network();
    let mut p = TripOptionsParams::default();
    p.date = 20260715;
    p.departure_time = 28_500;
    p.time_window = 1;
    p.max_trip_duration = 60;
    p.max_walk_time = 5;
    p.max_rides = 2;
    p.transit_modes = TransitMode::ALL.to_vec();
    p.criteria = vec![Criterion::Time];
    p.max_options = 1;
    p.n_threads = 1;

    // The kernel takes (latitude, longitude). Each pair keeps its slot.
    let a = (38.900, -77.050);
    let b = (38.910, -77.030);
    let choices = kernel::trip_options(net, &[a, b], &[b, a], &p)?;
    let mut rows: Vec<Vec<Itinerary>> = Vec::with_capacity(choices.len());
    for pair in choices {
        let paths = pair
            .into_iter()
            .map(|option| option.itinerary.ok_or("missing itinerary"))
            .collect::<Result<_, _>>()?;
        rows.push(paths);
    }
    // These are also the rows accepted by kernel::write_itineraries_csv.
    let first = &rows[0][0];
    assert_eq!(first.departure_s + first.total_duration_s, 30_601);
    assert!(rows[1].is_empty());
    assert!(first.legs.iter().all(|l| !l.expected_wait));
    println!(
        "{} pairs, first trip {} s",
        rows.len(),
        first.total_duration_s
    );
    Ok(())
}
