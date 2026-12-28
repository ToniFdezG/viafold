//! Serialize borrowed kernel rows at the boundary. The kernel stays
//! independent of the protocol and requires no serialization framework.
use super::Response;
use serde::{Serialize, Serializer};
use viafold::{CancelToken, Engine, FleetGrid, FleetRequest, SupplyRequest, kernel as k};

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Supply<'a> {
    Band(#[serde(with = "Band")] &'a k::SupplyRow<'a>),
    Excluded { single_calls: u64 },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Fleet<'a> {
    Run(#[serde(with = "Run")] k::VehicleRun<'a>),
    Summary(#[serde(with = "Summary")] k::FleetSummary<'a>),
    Excluded { single_calls: u64 },
}

#[derive(Serialize)]
#[serde(remote = "k::SupplyRow")]
struct Band<'a> {
    feed: Option<&'a str>,
    route: &'a str,
    short_name: Option<&'a str>,
    route_type: i32,
    direction: Option<u8>,
    pattern: Option<u32>,
    band: usize,
    start_s: i32,
    end_s: i32,
    trips: u32,
    headway_only: u32,
    estimated: u32,
    zero_duration: u32,
    first_s: i32,
    last_s: i32,
    mean_headway_s: Option<f64>,
    max_headway_s: Option<i64>,
    running_s: [f64; 3],
    mean_distance_m: Option<f64>,
    speed_kmh: Option<f64>,
    vehicle_hours: f64,
    vehicle_km: Option<f64>,
    cycle_s: Option<f64>,
    assumed_return: Option<bool>,
    vehicles: Option<u64>,
}

#[derive(Serialize)]
#[serde(remote = "k::VehicleRun")]
struct Run<'a> {
    feed: Option<&'a str>,
    route: &'a str,
    trip: &'a str,
    block: Option<&'a str>,
    linked: bool,
    vehicle: u32,
    order: u32,
    from: &'a str,
    to: &'a str,
    departure_s: i32,
    arrival_s: i32,
    headway_only: bool,
    estimated: bool,
}

fn grid<S: Serializer>(g: &Option<k::ServiceGrid>, s: S) -> Result<S::Ok, S::Error> {
    g.map(|v| FleetGrid {
        start_s: v.start_s,
        end_s: v.end_s,
        step_s: v.step_s,
    })
    .serialize(s)
}

#[derive(Serialize)]
#[serde(remote = "k::FleetSummary")]
struct Summary<'a> {
    feed: Option<&'a str>,
    route: Option<&'a str>,
    trips: u32,
    headway_only: u32,
    estimated: u32,
    zero_duration: u32,
    linked: u32,
    vehicles: u32,
    peak: u32,
    peak_s: Option<i32>,
    running_s: u64,
    idle_s: u64,
    conflicts: u32,
    #[serde(serialize_with = "grid")]
    grid: Option<k::ServiceGrid>,
    in_service: Vec<u32>,
}

pub(super) fn supply(
    engine: &Engine,
    q: &SupplyRequest,
    cancel: &CancelToken,
    emit: &mut dyn FnMut(Response<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let report = engine.supply_with_cancel(q, cancel)?;
    if report.excluded_single_calls > 0 {
        emit(Response::SupplyRow(Supply::Excluded {
            single_calls: report.excluded_single_calls,
        }))?;
    }
    for r in report.rows {
        cancel.check().map_err(|e| e.to_string())?;
        emit(Response::SupplyRow(Supply::Band(&r)))?;
    }
    cancel.check().map_err(|e| e.to_string())
}

pub(super) fn fleet(
    engine: &Engine,
    q: &FleetRequest,
    cancel: &CancelToken,
    emit: &mut dyn FnMut(Response<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let report =
        engine.fleet_with_cancel(q, cancel, |r| emit(Response::FleetRow(Fleet::Run(r))))?;
    if report.excluded_single_calls > 0 {
        emit(Response::FleetRow(Fleet::Excluded {
            single_calls: report.excluded_single_calls,
        }))?;
    }
    for r in report.rows {
        cancel.check().map_err(|e| e.to_string())?;
        emit(Response::FleetRow(Fleet::Summary(r)))?;
    }
    cancel.check().map_err(|e| e.to_string())
}
