// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Internal routing algorithms for Viafold. See the repository architecture and license map.
//! Matrices and itinerary reconstruction share the same street layer and timetable.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

/// Snapshot version for newly built networks. See [`Network::graph_format`] for an individual graph.
pub const GRAPH_FORMAT: u32 = saved::FORMAT;

mod cancel;
mod completion;
mod elevation;
mod error;
mod fares;
mod fastmath;
mod fastmath_trig;
mod fdlibm;
mod gtfs;
mod inspect;
mod isochrone;
mod itinerary;
mod jcompat;
mod location;
mod network;
mod options;
mod osm;
mod output;
mod patterns;
mod publication;
pub use publication::write_new;
mod rows;
mod saved;
pub use saved::{GraphFile, GraphRevision};
mod shared;
mod street;
mod supply;
pub use supply::{
    transit_supply, transit_vehicles, FleetSummary, ServiceGrid, ServiceReport, SupplyBy,
    SupplyParams, SupplyRow, VehicleRun, VehiclesParams,
};
mod sys;
#[cfg(test)]
mod test_support;
mod transit;
mod transit_scenario;

pub use cancel::{CancelToken, RouteError};
pub use elevation::Elevation;
pub use error::{NetworkError, NetworkErrorKind};
pub use fares::{
    read_fare_structure, write_fare_structure, FarePerRoute, FarePerTransfer, FarePerType,
    FareStructure, InitialTransfers,
};
pub use gtfs::validate::{gtfs_errors, gtfs_report, GtfsErrorPriority, GtfsFeedError, GtfsReport};
pub use inspect::{Snap, StreetVertices, TransitRoutes, TransitStops};
pub use isochrone::{
    isochrone_cutoffs, isochrone_lines, isochrone_polygons, isochrone_trip_limit, IsochroneLine,
    IsochronePolygon, Polygon, StreetEdges, TravelTimeSurface, WebMercatorGrid,
};
pub use itinerary::{
    frequency_assignment, journey_durations, journey_series, journey_times, journey_traces,
    stop_walks, write_itineraries_csv, write_itineraries_csv_with, Call, Catalogue,
    CataloguePattern, EventSource, ExpectedTime, FrequencyDemand, FrequencyResult, FrequencyRide,
    Itinerary, ItineraryColumns, ItineraryLeg, JourneyDuration, JourneyOutcome, JourneyRide,
    JourneyTime, JourneyTrace, JourneyWindow, Platform, RideSource, StopWalk, StopWalkParams,
    StopWalks, Vehicle,
};
pub use location::{
    allocate_budget, allocate_budget_with, distance_pairs, floating_catchment, locate_facilities,
    BudgetAllocation, BudgetCriterion, BudgetGroup, BudgetRules, CostTable, DistancePairs,
    FloatingCatchment, FloatingCatchmentParams, LocationModel, LocationParams, LocationSolution,
    MinuteRows, SecondRows,
};
pub use network::{
    apply_transit_scenario, arrival_travel_time_matrix, build_from_bytes,
    build_from_bytes_with_elevation, build_from_dir, build_network, expanded_travel_time_matrix,
    find_snap, pareto_frontier, setup_fare_structure, setup_fare_structure_with_transfers,
    street_accessibility, street_edges, street_travel_time_matrix, street_travel_time_surface,
    street_vertices, transit_accessibility, transit_patterns, transit_routes,
    transit_scenario_summary, transit_service_dates, transit_stops, transit_travel_time_matrix,
    transit_travel_time_surface, Network,
};
pub use options::{
    trip_options, write_trip_options_csv, write_trip_options_csv_with, Criterion,
    DepartureSampling, OptionGrouping, TimingPolicy, TripOption, TripOptionsParams,
};
pub use output::CsvOutput;
pub use patterns::{
    PatternDistances, PatternFrequencies, PatternRows, PatternStopTimes, PatternStops,
    PatternTrips, TransitPatterns,
};
pub use street::{
    AccessProfile, BuildOptions, CarSpeeds, LtsChange, LtsLine, Mode, RouteParams, Scenario,
    SpeedPolygon, StreetEngine, StreetMatrix, StreetNetwork,
};
pub use transit::accessibility::{
    accessibility_trip_limits, Accessibility, AccessibilityParams, Destinations,
};
pub use transit::decay::DecayFunction;
pub use transit::expanded::{arrival_departure, Breakdown, ExpandedMatrix, ExpandedRow};
pub use transit::input::BuildInputs;
pub use transit::layer::{gtfs_files_in_dir, DroppedTrips, FeedReport, TransitLayer};
pub use transit::matrix::{
    validate_date, validate_percentiles, TransitBatch, TransitMatrix, TransitParams,
};
pub use transit::pareto::{ParetoFrontier, ParetoRow};
pub use transit::raptor::TransitMode;
pub use transit::routes::RouteSelection;
pub use transit::station::{PathwayTiming, StationOptions, StationPath, StationStep};
pub use transit::update::{apply_trip_updates, CallChange, CallUpdate, Prediction, TripUpdate};
pub use transit::window::{calendar_window, calendar_window_with_cancel, CalendarWindow};
pub use transit_scenario::{
    HeadwayPeriod, NewStop, StretchTimes, TransitChange, TransitModification,
    TransitScenarioSummary,
};

/// Version of this crate, as published.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
