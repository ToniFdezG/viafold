//! Exercise the synthetic service from scripts/make_schedules.py.
//! Standard output contains minutes in reader-independent order.
//! Standard error reports elapsed nanoseconds for each stage.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use viafold_kernel as k;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
struct Workload {
    batch: bool,
    readers: usize,
    repeats: usize,
    departure: i32,
}

impl Workload {
    fn parse(args: &[String]) -> Result<(&str, Self)> {
        let [graph, mode, readers, repeats, departure] = args else {
            return Err("expected GRAPH batch|separate READERS REPEATS DEPARTURE_SECONDS".into());
        };
        let batch = match mode.as_str() {
            "batch" => true,
            "separate" => false,
            _ => return Err("expected batch or separate".into()),
        };
        let readers = readers.parse()?;
        let repeats = repeats.parse()?;
        let departure = departure.parse()?;
        if !(1..=16).contains(&readers)
            || !(1..=10).contains(&repeats)
            || !(0..=57600).contains(&departure)
        {
            return Err("expected 1 to 16 readers, 1 to 10 repeats and 0 to 57600 seconds".into());
        }
        Ok((
            graph,
            Self {
                batch,
                readers,
                repeats,
                departure,
            },
        ))
    }
}

#[derive(Default)]
struct Report {
    minutes: Vec<Option<u32>>,
    elapsed: Vec<(&'static str, Duration)>,
}

// Latitude and longitude of a stop in the synthetic street grid.
fn point(pos: usize) -> (f64, f64) {
    let fraction = pos as f64 / 31.;
    (38.900 + 0.01 * fraction, -77.050 + 0.02 * fraction)
}

fn run(
    net: &k::Network,
    fares: &Arc<k::FareStructure>,
    work: Workload,
) -> std::result::Result<Report, k::RouteError> {
    let origins = [0, 1, 2, 0].map(point);
    let destinations = [0, 16, 31].map(point);
    let mut params = k::TransitParams::default();
    params.date = 20260715;
    params.departure_time = work.departure;
    params.seed = Some(1729);
    params.n_threads = 1;
    params.time_window = 2;
    params.draws_per_minute = 2;
    params.max_rides = 2;
    params.max_walk_time = 12;
    params.max_trip_duration = 60;
    params.percentiles = vec![10, 50, 90];
    params.walk_speed = 3.6;
    params.fare_structure = Some(Arc::clone(fares));

    let mut report = Report::default();
    for cap in [2.49, 2.50, 5.] {
        params.max_fare = cap;
        let mut batch = if work.batch {
            let at = Instant::now();
            let prepared =
                k::TransitBatch::new(net, &origins, &destinations, &params)?.reuse_access();
            report.elapsed.push(("prepare", at.elapsed()));
            Some(prepared)
        } else {
            None
        };
        for _ in 0..work.repeats {
            let start = report.minutes.len();
            for offset in [0, 817, 0] {
                let t = work.departure + offset;
                let at = Instant::now();
                let result = if let Some(b) = &mut batch {
                    b.matrix(t, 0..origins.len())?
                } else {
                    let mut query = params.clone();
                    query.departure_time = t;
                    k::transit_travel_time_matrix(net, &origins, &destinations, &query)?
                };
                report.elapsed.push(("route", at.elapsed()));
                assert_eq!(result.percentiles(), params.percentiles);
                for row in result.rows() {
                    report.minutes.extend_from_slice(row);
                }
            }
            let cells = &report.minutes[start..];
            let width = origins.len() * destinations.len() * params.percentiles.len();
            assert_eq!(cells.len(), width * 3);
            assert_eq!(cells[..width], cells[2 * width..]);
        }
    }
    Ok(report)
}

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let (path, work) = Workload::parse(&args)?;
    let at = Instant::now();
    let graph = k::Network::load(path)?;
    let mut policy = k::setup_fare_structure(&graph, 2.50, "GENERIC")?;
    policy.max_discounted_transfers = 0.;
    let fares = Arc::new(policy);
    eprintln!("load {}", at.elapsed().as_nanos());

    // Never leave peers waiting for a reader that could not start.
    let gate = Mutex::new(());
    let reports = std::thread::scope(|scope| {
        let start = gate.lock().unwrap();
        let jobs: Vec<_> = (0..work.readers)
            .map(|_| {
                scope.spawn(|| {
                    drop(gate.lock().unwrap());
                    run(&graph, &fares, work)
                })
            })
            .collect();
        drop(start);
        jobs.into_iter()
            .map(|job| job.join().expect("reader panicked"))
            .collect::<std::result::Result<Vec<_>, _>>()
    })?;
    let reference = &reports[0].minutes;
    for report in &reports {
        assert_eq!(&report.minutes, reference);
        for (stage, elapsed) in &report.elapsed {
            eprintln!("{stage} {}", elapsed.as_nanos());
        }
    }
    for value in reference {
        println!("{}", value.map_or(-1, i64::from));
    }
    Ok(())
}
