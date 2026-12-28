//! Operational studies on a single timetable date with no passenger search.
use crate::{CancelToken, Engine, RouteFilter, checkpoint};
use serde::{Deserialize, Serialize};
use viafold_kernel::{self as k, FleetSummary, ServiceReport, SupplyRow, VehicleRun};

/// How to combine departures within each time band.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupplyGroup {
    /// Distinguish each direction, retaining the group without a direction.
    #[default]
    RouteDirection,
    /// Pool directions on the same line.
    Route,
    /// Use graph patterns, keeping branches separate.
    Pattern,
}

/// Service on the selected routes and service date. A time band selects
/// by first departure, including its start and excluding its end.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplyRequest {
    /// Service date in YYYYMMDD.
    pub date: u32,
    /// No bands selects the entire day, including extended departures.
    #[serde(default)]
    pub bands: Vec<(i32, i32)>,
    /// Group within a feed. Defaults to line and direction.
    #[serde(default)]
    pub by: SupplyGroup,
    /// Time spent at each terminal in the cycle estimate, in seconds.
    #[serde(default = "cycle_turn")]
    pub layover_s: u32,
    /// Include or exclude scoped lines.
    pub route_filter: Option<RouteFilter>,
}

fn cycle_turn() -> u32 {
    k::SupplyParams::default().layover_s
}

/// Optional sampling instants for vehicle occupancy. The exact peak
/// always covers all selected trips, including those outside the grid.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FleetGrid {
    /// Inclusive first service second.
    pub start_s: i32,
    /// Exclusive limit in service seconds.
    pub end_s: i32,
    /// Positive separation in seconds.
    pub step_s: u32,
}

/// Vehicle accounting for one service day.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetRequest {
    /// Service date in YYYYMMDD.
    pub date: u32,
    /// Minimum turn for inferred assignments, in seconds.
    #[serde(default)]
    pub layover_s: u32,
    /// Maximum distance in metres between adjacent stops in a terminal cluster.
    #[serde(default)]
    pub terminal_radius_m: f64,
    /// Restrict assignment to a subset of lines.
    pub route_filter: Option<RouteFilter>,
    /// Optionally sample the time profile for each line and the network.
    pub grid: Option<FleetGrid>,
    /// Also stream each trip and its assigned vehicle before the summaries.
    #[serde(default)]
    pub include_runs: bool,
}

impl Engine {
    fn service_routes(
        &self,
        filter: Option<&RouteFilter>,
    ) -> Result<Option<k::RouteSelection>, String> {
        let layer = self
            .network
            .transit()
            .ok_or("service analysis requires a timetable")?;
        filter.map(|f| f.resolve(layer)).transpose()
    }

    /// Summarize nonempty bands and return the count of excluded one-call templates.
    pub fn supply(&self, q: &SupplyRequest) -> Result<ServiceReport<SupplyRow<'_>>, String> {
        self.supply_with_cancel(q, &CancelToken::new())
    }

    /// As [supply](Self::supply), with cooperative cancellation.
    pub fn supply_with_cancel(
        &self,
        q: &SupplyRequest,
        cancel: &CancelToken,
    ) -> Result<ServiceReport<SupplyRow<'_>>, String> {
        checkpoint(cancel)?;
        let mut p = k::SupplyParams::default();
        p.routes = self.service_routes(q.route_filter.as_ref())?;
        p.by = match q.by {
            SupplyGroup::RouteDirection => k::SupplyBy::RouteDirection,
            SupplyGroup::Route => k::SupplyBy::Route,
            SupplyGroup::Pattern => k::SupplyBy::Pattern,
        };
        p.time_bands.clone_from(&q.bands);
        p.layover_s = q.layover_s;
        p.cancel = cancel.clone();
        k::transit_supply(&self.network, q.date, &p).map_err(|e| e.to_string())
    }

    /// Return line and network summaries, sending runs to the sink if requested.
    /// Discard previous output on failure.
    pub fn fleet<'a>(
        &'a self,
        q: &FleetRequest,
        emit: impl FnMut(VehicleRun<'a>) -> Result<(), String>,
    ) -> Result<ServiceReport<FleetSummary<'a>>, String> {
        self.fleet_with_cancel(q, &CancelToken::new(), emit)
    }

    /// As [fleet](Self::fleet), with cooperative cancellation.
    pub fn fleet_with_cancel<'a>(
        &'a self,
        q: &FleetRequest,
        cancel: &CancelToken,
        mut emit: impl FnMut(VehicleRun<'a>) -> Result<(), String>,
    ) -> Result<ServiceReport<FleetSummary<'a>>, String> {
        checkpoint(cancel)?;
        let mut p = k::VehiclesParams::default();
        p.cancel = cancel.clone();
        p.layover_s = q.layover_s;
        p.terminal_radius_m = q.terminal_radius_m;
        p.routes = self.service_routes(q.route_filter.as_ref())?;
        p.grid = q.grid.map(|g| k::ServiceGrid {
            start_s: g.start_s,
            end_s: g.end_s,
            step_s: g.step_s,
        });
        k::transit_vehicles(&self.network, q.date, &p, |r| {
            if q.include_runs {
                emit(r).map_err(k::RouteError::Invalid)?;
            }
            Ok(())
        })
        .map_err(|e| e.to_string())
    }
}
