//! Exercise shared fare policies on the bundled two-feed network.
//! Print graph and policy load time, then validation, matrix and journey
//! times for each reader and round. All timings are in nanoseconds.
use std::sync::{Arc, Mutex};
use std::time::Instant;
use viafold_kernel as k;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Latitude, longitude in the synthetic street grid.
const A: (f64, f64) = (38.900, -77.050);
const X: (f64, f64) = (38.905, -77.040);
const B: (f64, f64) = (38.910, -77.030);

struct Workload {
    types: usize,
    rules: String,
    readers: usize,
    rounds: usize,
}

impl Workload {
    fn parse() -> Result<Self> {
        let args: Vec<_> = std::env::args().skip(1).collect();
        let [types, rules, readers, rounds] = args.as_slice() else {
            return Err("expected TYPES one|cycle|varied|all READERS ROUNDS".into());
        };
        let types = types.parse()?;
        let readers = readers.parse()?;
        let rounds = rounds.parse()?;
        let max_types = match rules.as_str() {
            "one" | "cycle" | "varied" => 1024,
            "all" => 512,
            _ => return Err("unknown rule layout".into()),
        };
        if !(1..=max_types).contains(&types) {
            return Err(format!("expected 1 to {max_types} types for {rules}").into());
        }
        if !(1..=16).contains(&readers) || !(1..=120).contains(&rounds) {
            return Err("expected 1 to 16 readers and 1 to 120 rounds".into());
        }
        Ok(Self {
            types,
            rules: rules.clone(),
            readers,
            rounds,
        })
    }

    fn policy(&self, net: &k::Network) -> Result<k::FareStructure> {
        let mut policy = k::setup_fare_structure(net, 2.50, "GENERIC")?;
        let mut kind = policy.fares_per_type.pop().unwrap();
        let varied = self.rules == "varied";
        for i in 0..self.types {
            kind.fare_type = Some(format!("t{i}"));
            if varied && i >= 2 {
                kind.fare = 1. + (i % 311) as f64 / 100.;
            }
            policy.fares_per_type.push(kind.clone());
        }
        for row in &mut policy.fares_per_route {
            let second = self.types > 1 && row.route_id.as_deref() == Some("R2");
            row.fare_type = Some(if second { "t1" } else { "t0" }.into());
        }
        // Only t0 -> t1 is used by this itinerary, or t0 -> t0 for one type.
        let template = policy.fares_per_transfer.pop().unwrap();
        let mut add = |from: usize, to: usize| {
            let mut row = template.clone();
            row.first_leg = Some(format!("t{from}"));
            row.second_leg = Some(format!("t{to}"));
            if varied && from != 0 {
                row.fare = 1. + ((3 * from + to) % 277) as f64 / 100.;
            }
            policy.fares_per_transfer.push(row);
        };
        for from in 0..self.types {
            if self.rules == "all" {
                for to in 0..self.types {
                    add(from, to);
                }
            } else {
                add(from, (from + 1) % self.types);
                if self.rules == "one" {
                    break;
                }
            }
        }
        Ok(policy)
    }
}

fn read(net: &k::Network, policy: &Arc<k::FareStructure>, rounds: usize) -> Vec<[u128; 3]> {
    let mut matrix = k::TransitParams::default();
    matrix.date = 20260715;
    matrix.departure_time = 28_500;
    matrix.time_window = 1;
    matrix.max_walk_time = 5;
    matrix.max_trip_duration = 60;
    matrix.draws_per_minute = 1;
    matrix.max_rides = 2;
    matrix.n_threads = 1;
    matrix.seed = Some(1729);
    matrix.fare_structure = Some(Arc::clone(policy));

    let mut journey = k::TripOptionsParams::default();
    journey.date = matrix.date;
    journey.departure_time = matrix.departure_time;
    journey.transit_modes = k::TransitMode::ALL.to_vec();
    journey.time_window = matrix.time_window;
    journey.max_walk_time = matrix.max_walk_time;
    journey.max_trip_duration = matrix.max_trip_duration;
    journey.max_rides = matrix.max_rides;
    journey.max_options = 1;
    journey.criteria = vec![k::Criterion::Time, k::Criterion::Fare];
    journey.n_threads = 1;
    journey.fare_structure = Some(Arc::clone(policy));

    let mut times = Vec::with_capacity(rounds);
    for i in 0..rounds {
        let cap = [2.50, 2.49, 5.00][i % 3];
        matrix.max_fare = cap;
        journey.max_fare = cap;
        let start = Instant::now();
        policy.validate_for(net).unwrap();
        let validation = start.elapsed().as_nanos();
        let start = Instant::now();
        let result = k::transit_travel_time_matrix(net, &[A; 8], &[X, B], &matrix).unwrap();
        let search = start.elapsed().as_nanos();
        let expected = if cap < 2.50 {
            [None, None]
        } else {
            [Some(14), Some(34)]
        };
        for origin in 0..8 {
            assert_eq!(result.row(origin), expected);
        }
        let start = Instant::now();
        let rows = k::trip_options(net, &[A], &[B], &journey).unwrap();
        let route = start.elapsed().as_nanos();
        if cap < 2.50 {
            assert!(rows[0].is_empty());
        } else {
            assert_eq!(
                rows[0][0].itinerary.as_ref().unwrap().total_fare,
                Some(2.50)
            );
        }
        times.push([validation, search, route]);
    }
    times
}

fn main() -> Result<()> {
    let work = Workload::parse()?;
    let start = Instant::now();
    let streets = std::fs::read("tests/fixtures/grid.osm.pbf")?;
    let feed = std::fs::read("tests/fixtures/fixture.zip")?;
    let net = &k::build_from_bytes(
        &streets,
        &[("west.zip", &feed), ("east.zip", &feed)],
        &Default::default(),
    )?;
    let policy = &Arc::new(work.policy(net)?);
    let load = start.elapsed().as_nanos();
    // Release all readers after spawning. Nobody waits for a failed peer
    // between rounds. Only the initial start uses a lock.
    let gate = Mutex::new(());
    let times = std::thread::scope(|scope| {
        let start = gate.lock().unwrap();
        let handles: Vec<_> = (0..work.readers)
            .map(|_| {
                scope.spawn(|| {
                    drop(gate.lock().unwrap());
                    read(net, policy, work.rounds)
                })
            })
            .collect();
        drop(start);
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    println!("{load}");
    for reader in times {
        for [validation, search, route] in reader {
            println!("{validation} {search} {route}");
        }
    }
    Ok(())
}
