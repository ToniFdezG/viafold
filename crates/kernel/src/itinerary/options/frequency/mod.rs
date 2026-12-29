//! Stationary service assignment. The street graph and profile are the
//! ones used by detailed journeys. A strategy contains expected durations,
//! never a fabricated departure or a prediction for a particular vehicle.

mod choice;
mod load;
mod strategy;
mod supply;
mod transfer;

use super::{dispatch, Point, Shared};
use crate::{Criterion, Mode, Network, RouteError, TripOptionsParams};

type Result<T> = std::result::Result<T, RouteError>;
const MAX_CALLS: usize = 1_000_000;
const MAX_CHOICES: usize = 2_000_000;
const MAX_RIDES: usize = 1_000_000;

fn invalid(message: &str) -> RouteError {
    RouteError::Invalid(message.into())
}

/// One weighted origin and destination. Native points are (latitude,
/// longitude). Multiple records at the same pair add independent demand.
#[derive(Clone, Copy, Debug)]
pub struct FrequencyDemand {
    /// Origin, in degrees.
    pub origin: (f64, f64),
    /// Destination, in degrees.
    pub destination: (f64, f64),
    /// Start of a first-departure service band, seconds after midnight.
    pub start_s: i32,
    /// Positive, finite number of passengers.
    pub passengers: f64,
}

/// Per-passenger expectations under a first-arriving-line strategy.
/// Walking-only solutions have zero boardings and no estimated wait.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ExpectedTime {
    /// Access, transfers, egress and station connection time in seconds.
    pub walking_s: f64,
    /// Seconds in vehicles, including dwell at intermediate calls.
    pub riding_s: f64,
    /// Combined service waits and required margins, in seconds.
    pub waiting_s: f64,
    /// Mean number of vehicles boarded, which may be fractional.
    pub boardings: f64,
}

impl ExpectedTime {
    /// Mean door-to-door seconds, before any presentation rounding.
    pub fn total_s(&self) -> f64 {
        self.walking_s + self.riding_s + self.waiting_s
    }
}

/// Weighted interval on a pooled line. No departure time can be inferred.
/// Several intervals may refer to the same line and positions.
#[derive(Clone, Copy, Debug)]
pub struct FrequencyRide {
    /// Pattern on the selected timetable snapshot.
    pub pattern: u32,
    /// Schedule index for looking up stops and direction only.
    pub sample_trip: u32,
    /// Zero-based boarding position.
    pub board_pos: u32,
    /// Zero-based alighting position, strictly after boarding.
    pub alight_pos: u32,
    /// Continues the previous ride without boarding a new vehicle.
    pub stay_seated: bool,
    /// True when the passenger leaves the vehicle at the end of this interval.
    pub alights: bool,
    /// True for access boardings and false for transfers and continuations.
    pub first: bool,
    /// Mean in-vehicle seconds, including any dwell before a continuation.
    pub riding_s: f64,
    /// Weight assigned to the interval.
    pub passengers: f64,
}

/// Results for sparse demand. Ride flows combine origins using the same
/// strategy. Their order is internal and carries no temporal meaning.
#[derive(Debug, Default)]
pub struct FrequencyResult {
    /// In input order. None means unreachable within the requested limits.
    pub pairs: Vec<Option<ExpectedTime>>,
    /// Pooled boardings for accumulating line, stop and segment loads.
    pub rides: Vec<FrequencyRide>,
}

fn key(p: Point) -> (u64, u64) {
    (p.0.to_bits(), p.1.to_bits())
}

/// Board the first suitable line at each stop. Rates use the number
/// of first departures in each half-open band of `window_s` seconds.
/// The query must allow estimates, walk to and from transit and have
/// no fare or deadline constraint. One to eight boardings are supported.
/// Invalid, unrepresentable or over-budget inputs return an error before
/// the caller receives any result. A scheduled continuation is charged to its original boarding.
pub fn frequency_assignment(
    network: &Network,
    demand: &[FrequencyDemand],
    window_s: u32,
    params: &TripOptionsParams,
) -> Result<FrequencyResult> {
    params.cancel.check()?;
    if !(1..=65536).contains(&demand.len()) || !(1..=172800).contains(&window_s) {
        return Err(invalid("invalid frequency assignment size or window"));
    }
    if params.mode != Mode::Walk
        || params.egress_mode != Mode::Walk
        || params.transit_modes.is_empty()
        || !params.timing.allow_estimates
        || params.arrive_by_s.is_some()
        || params.fare_structure.is_some()
        || params.max_fare != f64::INFINITY
        || !(1..=8).contains(&params.max_rides)
    {
        return Err(invalid("frequency assignment requires walking, transit, estimates and 1..8 rides without fare or deadline constraints"));
    }
    let mut total = 0.;
    let mut origins = Vec::with_capacity(demand.len());
    let mut destinations = Vec::with_capacity(demand.len());
    for r in demand {
        total += r.passengers;
        let valid =
            |(lat, lon): Point| (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
        if r.passengers <= 0.
            || !total.is_finite()
            || !(0..=172800 - window_s as i32).contains(&r.start_s)
            || !valid(r.origin)
            || !valid(r.destination)
        {
            return Err(invalid(
                "invalid frequency assignment demand or service window",
            ));
        }
        origins.push(r.origin);
        destinations.push(r.destination);
    }
    network.check_stair_time_factor(params.timing.stairs_time_factor)?;
    let mut p = params.clone();
    p.departure_time = demand[0].start_s;
    p.time_window = 1;
    p.criteria = vec![Criterion::Time];
    p.itineraries = false;
    let tuned = network.at_pathway_speed(p.walk_speed, p.timing.pathway_timing, &p.cancel)?;
    let mut result = dispatch(
        network.street(),
        network.tuned_pair(&tuned),
        &origins,
        &destinations,
        &p,
        &network.option_cache,
        |sh| Ok(vec![run(sh, demand, window_s as i32)?]),
    )?;
    Ok(result.pop().expect("single frequency result"))
}

fn run(sh: &Shared, demand: &[FrequencyDemand], width: i32) -> Result<FrequencyResult> {
    let sn = sh.search_net.as_ref().expect("transit dispatch");
    let cancel = &sh.p.cancel;
    if sn.layer.n_stops() > MAX_CALLS {
        return Err(invalid("frequency assignment exceeds the stop limit"));
    }
    let mut result = FrequencyResult {
        pairs: vec![None; demand.len()],
        rides: vec![],
    };
    let mut order: Vec<_> = (0..demand.len()).collect();
    order.sort_unstable_by_key(|&i| {
        let r = demand[i];
        (r.start_s, key(r.destination), key(r.origin), i)
    });
    let mut verified = transfer::Verified::default();
    for band in order.chunk_by(|&i, &j| demand[i].start_s == demand[j].start_s) {
        let lo = demand[band[0]].start_s;
        let lines = supply::lines(sn, lo, lo + width, cancel)?;
        let delay = f64::from(width) * if sn.cfg.timing.full_headway { 1. } else { 0.5 };
        let model = strategy::Model {
            sh,
            sn,
            lines: &lines,
            delay,
        };
        for dest in band.chunk_by(|&i, &j| key(demand[i].destination) == key(demand[j].destination))
        {
            cancel.check()?;
            model.assign(demand, dest, &mut verified, &mut result)?;
        }
    }
    cancel.check()?;
    Ok(result)
}
