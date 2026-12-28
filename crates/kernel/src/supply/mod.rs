//! Service on one GTFS date. Scan active schedules once and pass whole
//! frequency periods downstream. A schedule is never a measured vehicle.
mod bands;
mod fleet;
mod length;
pub use bands::{transit_supply, SupplyBy, SupplyParams, SupplyRow};
pub use fleet::{transit_vehicles, FleetSummary, ServiceGrid, VehicleRun, VehiclesParams};
pub(crate) use length::Lengths;

use crate::transit::matrix::weekday;
use crate::{CancelToken, Network, RouteError, RouteSelection, TransitLayer};

type Result<T> = std::result::Result<T, RouteError>;
const MAX_DEPARTURES: u32 = 5_000_000;

fn invalid(message: &str) -> RouteError {
    RouteError::Invalid(message.to_owned())
}

/// Selected service and data quality on one date.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceReport<T> {
    /// Nonempty groups for supply, or route and network summaries for fleet.
    pub rows: Vec<T>,
    /// Active templates with only one call on the selected routes before
    /// clipping to bands. They have no movement between two stops.
    pub excluded_single_calls: u64,
}

/// One run or one arithmetic series, bounded by the referenced template.
#[derive(Clone, Copy, Debug)]
struct Series {
    pattern: u32,
    trip: u32,
    first: i32,
    step: i32,
    count: u32,
    running: i32,
    headway_only: bool,
    estimated: bool,
}

impl Series {
    fn last(self) -> i32 {
        // Validated by visit(), including the last arrival.
        (i64::from(self.first) + i64::from(self.count - 1) * i64::from(self.step)) as i32
    }
    fn clip(self, lo: i32, hi: i32) -> Option<Self> {
        if self.first >= hi || self.last() < lo {
            return None;
        }
        if self.count == 1 {
            return Some(self);
        }
        let step = i64::from(self.step);
        let before = |time: i32| {
            ((i64::from(time) - i64::from(self.first) + step - 1) / step)
                .clamp(0, i64::from(self.count))
        };
        let a = before(lo);
        let b = before(hi);
        (a < b).then(|| Self {
            first: (i64::from(self.first) + a * step) as i32,
            count: (b - a) as u32,
            ..self
        })
    }
}

fn layer(network: &Network) -> Result<&TransitLayer> {
    network
        .transit()
        .ok_or_else(|| invalid("service analysis requires a timetable"))
}

fn visit(
    layer: &TransitLayer,
    date: u32,
    routes: Option<&RouteSelection>,
    cancel: &CancelToken,
    mut emit: impl FnMut(Series) -> Result<()>,
) -> Result<u64> {
    cancel.check()?;
    crate::validate_date(date)?;
    let mut excluded = 0;
    let active = layer.active_services(date, weekday(date));
    for (p, pat) in layer.patterns.iter().enumerate() {
        cancel.check()?;
        if routes.is_some_and(|r| !r.permits(layer.route_key(pat))) {
            continue;
        }
        for (t, trip) in pat.trips.iter().enumerate() {
            if t % 1024 == 0 {
                cancel.check()?;
            }
            if !active[trip.service as usize] {
                continue;
            }
            // A one-call dwell may have a later departure than arrival.
            // Neither negative running time nor a new vehicle is justified.
            if pat.stops.len() == 1 {
                excluded += 1;
                continue;
            }
            let (Some(&dep), Some(&arr)) = (trip.departures().first(), trip.arrivals().last())
            else {
                return Err(invalid("vehicle run without endpoint times"));
            };
            if pat.stops.is_empty() {
                return Err(invalid("vehicle run without a terminal"));
            }
            let running = arr
                .checked_sub(dep)
                .filter(|v| *v >= 0)
                .ok_or_else(|| invalid("invalid service duration"))?;
            let base = Series {
                pattern: p as u32,
                trip: t as u32,
                first: dep,
                step: 0,
                count: 1,
                running,
                headway_only: false,
                estimated: !trip.published(0, true)
                    || !trip.published(trip.arrivals().len() - 1, false),
            };
            if !trip.is_frequency() {
                emit(base)?;
                continue;
            }
            // Loaders normalize offsets to the first departure. Treat
            // headway-only times as planning estimates, never fixed trips.
            for f in &trip.frequencies {
                if f.headway <= 0 || f.start >= f.end {
                    return Err(invalid("invalid frequency period in supply"));
                }
                let count = (i64::from(f.end) - 1 - i64::from(f.start)) / i64::from(f.headway) + 1;
                let last =
                    i64::from(f.start) + (count - 1) * i64::from(f.headway) + i64::from(running);
                if last > i64::from(i32::MAX) {
                    return Err(invalid("frequency arrival exceeds the service clock"));
                }
                emit(Series {
                    first: f.start,
                    step: f.headway,
                    count: count as u32,
                    estimated: base.estimated || !f.exact,
                    headway_only: !f.exact,
                    ..base
                })?;
            }
        }
    }
    cancel.check()?;
    Ok(excluded)
}

fn add_count(total: &mut u32, count: u32) -> Result<()> {
    if count > MAX_DEPARTURES - *total {
        return Err(invalid(
            "supply exceeds five million departures, narrow the request",
        ));
    }
    *total += count;
    Ok(())
}
