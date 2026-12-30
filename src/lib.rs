//! One resident OSM and GTFS network for independent matrices and detailed journeys.
//!
//! The service clock is local to the feed. Coordinates are WGS84 [longitude, latitude].
mod build_cache;
mod fingerprint;
pub use build_cache::BuildStatus;
mod validate;
pub use validate::{FeedCheck, FeedIssue, PopulationCoverage, validate_gtfs};
mod catalogue;
pub use catalogue::{
    CatalogueCursor, CatalogueRoute, CatalogueStop, Near, Routes, RoutesRequest, Stops,
    StopsRequest,
};
mod inspect;
mod station;
mod stop_access;
mod stop_board;
pub use inspect::{Call, FeedExclusions, Inventory, Period, Timetable, TimetableRequest};
pub use station::{StationPath, StationRequest, StationStep};
pub use stop_access::{
    AccessibleStop, StopAccess, StopAccessRequest, StopAccessStatus, StopDirection,
};
pub use stop_board::{BoardEntry, StopBoard, StopBoardRequest, StopEvent};
mod accessibility;
mod assignment;
pub use assignment::{
    AssignmentRequest, AssignmentRow, AssignmentSummary, CapacityRule, Crowding, Demand,
    FrequencyAssignmentRequest, FrequencyAssignmentRow, FrequencyJourney, FrequencyPair, Occupancy,
    PairLoad, RouteLoad, SegmentLoad, StopLoad, TripLoad, VehicleCapacity,
};
mod service;
pub use service::{FleetGrid, FleetRequest, SupplyGroup, SupplyRequest};
mod facilities;
pub use facilities::{
    Catchment, CatchmentRequest, CostEvidence, CostQuery, FacilityModel, FacilityPlan,
    FacilityRequest,
};
mod calendar;
mod clock;
pub use clock::{ClockInput, ClockReading, ClockRequest, ServiceClock};
mod journey;
mod journey_matrix;
mod journey_window;
pub use accessibility::{AccessibilityRequest, Decay, Score};
pub use journey_matrix::{
    DurationRow, JourneyCell, JourneyDuration, JourneyMatrixRequest, JourneyRow,
};
pub use journey_window::{JourneyWindowRequest, JourneyWindowResult, WindowChoice, WindowSample};
mod export;
pub use export::{ExportSummary, TableFormat, TableRequest};
mod matrix;
mod modes;
pub use modes::{Projection, RouteFilter, RouteKey, SnapRequest, TravelMode};
/// Backwards-compatible name for the shared mode type.
pub type MatrixMode = TravelMode;
/// Advanced Rust operations on the same network.
pub use viafold_kernel as kernel;
pub use viafold_kernel::{AccessProfile, CancelToken};
mod parallelism;
pub use parallelism::RoutingBudget;
mod policy;
pub use policy::{FrequencyWait, Interpolation, PathwayTiming, RoutePolicy, TransferSlackMode};
mod realtime;
pub use realtime::{
    Advisory, Alert, EntitySelector, Freshness, MAX_SNAPSHOT_BYTES, SnapshotInfo, Translation,
    TripDescriptor,
};
mod reach;
mod search;
mod via;
pub use reach::{Band, Feature, FeatureCollection, MultiPolygon, Reach, ReachRequest};
pub use via::{Chain, ViaRequest, Visit, VisitTimes};
mod shapes;

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use viafold_kernel::{BuildOptions, Network};
pub mod model;
pub use model::{Coordinate, Journey, Leg};

/// Limits shared by the matrix and path queries. The seed affects sampled matrices only.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Maximum walking minutes per leg.
    pub walk_minutes: u32,
    /// Maximum journey duration in minutes.
    pub trip_minutes: u32,
    /// Maximum boardings, including the first ride.
    pub rides: u32,
    /// Walking speed in km/h.
    pub walk_kmh: f64,
    /// Bicycle speed in km/h on rideable edges.
    pub bike_kmh: f64,
    /// Maximum bicycle level of traffic stress, from 1 to 4.
    pub bike_max_lts: u8,
    /// Maximum tolerated straight endpoint connector in metres.
    pub max_snap_m: Option<f64>,
    /// Only these transit mode names. None allows all supported modes.
    pub transit_modes: Option<Vec<String>>,
    /// Per-query restrictions on GTFS lines, intersected with transit_modes.
    pub route_filter: Option<RouteFilter>,
    /// Seed for frequency service, in 0..=i32::MAX.
    pub seed: u64,
    /// Maximum per-call parallelism. Zero would select all cores and is rejected.
    pub threads: usize,
    /// Allow times through 47:59:59 on the specified GTFS service date.
    /// No second calendar is implicitly activated.
    pub extended_hours: bool,
    /// Search across adjacent service dates on one elapsed time axis.
    pub adjacent_days: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            walk_minutes: 20,
            trip_minutes: 120,
            rides: 3,
            walk_kmh: 3.6,
            bike_kmh: 12.,
            bike_max_lts: 2,
            max_snap_m: None,
            transit_modes: None,
            route_filter: None,
            seed: 1729,
            threads: 1,
            extended_hours: false,
            adjacent_days: false,
        }
    }
}

impl Limits {
    /// Exclusive bound for query clocks on the same GTFS schedule.
    pub(crate) fn clock_end(&self) -> u32 {
        if self.extended_hours || self.adjacent_days {
            48 * 3600
        } else {
            24 * 3600
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !(1..=240).contains(&self.trip_minutes)
            || !(1..=self.trip_minutes).contains(&self.walk_minutes)
        {
            return Err("require 1 <= walk_minutes <= trip_minutes <= 240".into());
        }
        if !(1..=8).contains(&self.rides) || !(0.1..=12.0).contains(&self.walk_kmh) {
            return Err("expected 1..8 rides and walk_kmh in 0.1..12".into());
        }
        if !(1..=4).contains(&self.bike_max_lts) || !(0.1..=80.).contains(&self.bike_kmh) {
            return Err("expected bike_kmh in 0.1..80 and bike_max_lts in 1..4".into());
        }
        if self
            .max_snap_m
            .is_some_and(|m| !(0.0..=1600.0).contains(&m))
        {
            return Err("expected max_snap_m in 0..1600".into());
        }
        if self.transit_modes.is_some() {
            self.services()?;
        }
        if !(1..=8).contains(&self.threads) || self.seed > i32::MAX as u64 {
            return Err("expected 1..8 threads and a nonnegative 31-bit seed".into());
        }
        Ok(())
    }
}

/// A point-to-point query anchored to a GTFS service day.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRequest {
    /// Transit or a single street mode.
    #[serde(default)]
    pub mode: TravelMode,
    /// Calendar date YYYYMMDD.
    pub date: u32,
    /// Query clock in GTFS service seconds from local noon minus 12 hours.
    pub at_s: u32,
    /// Search for the latest departure meeting the deadline.
    #[serde(default)]
    pub arrive_by: bool,
    /// WGS84 departure point.
    pub origin: Coordinate,
    /// WGS84 arrival point.
    pub destination: Coordinate,
    /// Explicit schedule and station rules.
    #[serde(default)]
    pub policy: RoutePolicy,
    /// Opt in to estimates or conditional boarding and alighting.
    #[serde(default)]
    pub allow_estimates: bool,
    /// Resource and travel constraints.
    #[serde(default)]
    pub limits: Limits,
}

/// A candidate needing application-level feasibility checks.
#[derive(Debug, Serialize)]
pub struct Candidate {
    /// Seconds since midnight of the service day, including access time.
    pub departure_s: u32,
    /// Seconds since midnight of the service day, including egress time.
    pub arrival_s: u32,
    /// One or more ride endpoints use qualified or missing source times.
    pub estimated: bool,
    /// Zero-based walk legs whose returned shapes fail the endpoint checks.
    pub omitted_walk_shapes: Vec<usize>,
    /// Street projections in origin and destination order.
    pub snaps: [Projection; 2],
    /// Original kernel mode for each leg, in order, including walking.
    pub modes: Vec<String>,
    /// A typed, second-resolution journey with scoped IDs and geometry provenance.
    pub journey: Journey,
}

/// A single graph shared by all requests.
pub struct Engine {
    network: Network,
    snapshots: Vec<SnapshotInfo>,
    calendar: calendar::Cache,
    parallelism: parallelism::Parallelism,
}

fn checkpoint(cancel: &CancelToken) -> Result<(), String> {
    cancel.check().map_err(|e| e.to_string())
}

/// Convert from GeoJSON order once, at the edge of the routing core.
fn location(point: &Coordinate) -> Result<(f64, f64), String> {
    let (lat, lon) = (point.latitude(), point.longitude());
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err("expected finite [longitude, latitude] in WGS84 bounds".into());
    }
    Ok((lat, lon))
}

impl Engine {
    /// Read-only access for advanced kernel APIs, including scenarios and fares.
    pub fn network(&self) -> &Network {
        &self.network
    }

    /// Build from a PBF and optional GTFS ZIPs. Uses one PBF reader.
    pub fn build(dir: impl AsRef<Path>) -> Result<Self, String> {
        Self::build_with_profile(dir, AccessProfile::Standard)
    }

    /// Build a network with the same access restrictions for detailed
    /// journeys, time surfaces and matrices. Both street and GTFS data
    /// must cover the requested region.
    pub fn build_with_profile(
        dir: impl AsRef<Path>,
        profile: AccessProfile,
    ) -> Result<Self, String> {
        let mut opts = BuildOptions::default();
        opts.profile = profile;
        opts.n_threads = 1;
        Self::build_with_options(dir, &opts)
    }

    /// Build a network with explicit street and transit import options.
    /// The graph retains the resulting permissions and connections on
    /// reload. Rebuild to change them. A street-only graph is valid.
    /// Fails for unreadable inputs or a transit layer without a pattern
    /// or without any stop linked to the streets.
    pub fn build_with_options(
        dir: impl AsRef<Path>,
        options: &BuildOptions,
    ) -> Result<Self, String> {
        let net = viafold_kernel::build_from_dir(dir, options).map_err(|e| e.to_string())?;
        Self::new(net)
    }

    /// Take ownership of an existing network without serializing or cloning it.
    pub fn new(network: Network) -> Result<Self, String> {
        let snapshots = realtime::installed(&network)?;
        if let Some(layer) = network.transit() {
            if layer.n_linked_stops() == 0 || layer.n_patterns() == 0 {
                return Err("no transit patterns or no stops linked to streets".into());
            }
            let mut feeds = HashSet::new();
            if layer
                .feed_ids()
                .iter()
                .any(|id| id.trim().is_empty() || id.contains(':') || !feeds.insert(id))
            {
                return Err("feed IDs must be unique, nonempty and free of colons".into());
            }
        }
        Ok(Self {
            network,
            snapshots,
            calendar: Default::default(),
            parallelism: Default::default(),
        })
    }

    /// Load a trusted Viafold network with format, bounds and checksum checks.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::new(Network::load(path).map_err(|e| e.to_string())?)
    }

    /// Save this network atomically, replacing any previous file at this path.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), String> {
        self.network.save(path).map_err(|e| e.to_string())
    }

    /// Publish a complete graph without clobbering an existing entry.
    /// Concurrent writers need a filesystem with same-directory hard links.
    pub fn save_new(&self, path: impl AsRef<Path>) -> Result<(), String> {
        self.network.save_new(path).map_err(|e| e.to_string())
    }

    /// Nonfatal diagnostics reported by the network builder.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = self.network.build_warnings();
        if let Some(layer) = self.network.transit() {
            if layer.n_unpriced_paths() > 0 {
                warnings.push(
                    "some station paths lack usable duration or distance data and were excluded"
                        .into(),
                );
            }
            if layer.n_transfer_rules() > 0 {
                warnings.push("transfers.txt rules of types 0 through 3 apply to detailed journeys only. Sampled analysis uses physical transfer paths".into());
            }
            if layer.unsupported_trip_links() > 0 {
                warnings.push(
                    "frequency templates in transfers.txt cannot identify a linked vehicle".into(),
                );
            }
        }
        warnings
    }

    /// Return a candidate or None if no feasible path was found.
    /// Invalid inputs, unsupported clocks and estimates without opt-in are errors.
    pub fn route(&self, q: &RouteRequest) -> Result<Option<Candidate>, String> {
        self.route_with_cancel(q, &CancelToken::new())
    }

    /// As [route](Self::route), with cancellation for the entire query,
    /// including the fallback used to explain a strict miss.
    pub fn route_with_cancel(
        &self,
        q: &RouteRequest,
        cancel: &CancelToken,
    ) -> Result<Option<Candidate>, String> {
        Ok(self.plan_with_cancel(q, 1, cancel)?.pop())
    }

    /// Return up to 16 nondominated options at a single departure
    /// second. On a deadline, use the latest feasible departure for all
    /// options. One option keeps the time-only search.
    pub fn plan(&self, q: &RouteRequest, max_options: usize) -> Result<Vec<Candidate>, String> {
        self.plan_with_cancel(q, max_options, &CancelToken::new())
    }

    /// As [plan](Self::plan), with a caller-provided stop signal.
    pub fn plan_with_cancel(
        &self,
        q: &RouteRequest,
        max_options: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<Candidate>, String> {
        checkpoint(cancel)?;
        if !(1..=16).contains(&max_options) {
            return Err("max_options must be 1..16".into());
        }
        let (_, through) = search::window(q.at_s, q.arrive_by, &q.limits)?;
        let Some(pair) = self.prepare_pair(q, through as u32, cancel)? else {
            return Ok(Vec::new());
        };
        let options = search::search(&pair, q, q.allow_estimates, max_options, cancel)?;
        if options.is_empty()
            && q.mode == TravelMode::Transit
            && !q.allow_estimates
            && !search::search(&pair, q, true, 1, cancel)?.is_empty()
        {
            return Err("only estimated or conditional journeys found".into());
        }
        let candidates = options
            .into_iter()
            .map(|it| {
                checkpoint(cancel)?;
                self.candidate(q, it, pair.snaps, &pair.view)
            })
            .collect();
        checkpoint(cancel)?;
        candidates
    }

    fn candidate(
        &self,
        q: &RouteRequest,
        it: viafold_kernel::Itinerary,
        mut snaps: [Projection; 2],
        view: &calendar::View<'_>,
    ) -> Result<Candidate, String> {
        let departure_s = u32::try_from(it.departure_s).map_err(|_| "invalid departure")?;
        let arrival_s = u32::try_from(i64::from(it.departure_s) + i64::from(it.total_duration_s))
            .map_err(|_| "invalid arrival")?;
        let modes = it.legs.iter().map(|l| l.mode.clone()).collect();
        for (snap, leg) in snaps.iter_mut().zip([it.legs.first(), it.legs.last()]) {
            if leg.is_some_and(|l| l.at_station_entrance()) {
                snap.at_entrance = true;
                snap.connector_ms = Some(0);
            }
        }
        let mut journey = journey::convert(it, q.date, view, &q.policy)?;
        let estimated = journey.legs.iter().any(|l| matches!(l, Leg::Transit(t) if t.quality.schedule != model::ScheduleQuality::Timetable));
        if estimated && !q.allow_estimates {
            return Err("strict search returned an estimated journey".into());
        }
        let omitted_walk_shapes =
            shapes::check_endpoints(&mut journey, q.origin, q.destination, snaps);
        Ok(Candidate {
            departure_s,
            arrival_s,
            snaps,
            estimated,
            omitted_walk_shapes,
            modes,
            journey,
        })
    }
}

pub use matrix::{MatrixRequest, MatrixRow, Sampling};
