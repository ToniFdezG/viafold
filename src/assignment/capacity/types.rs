//! Optional comparison of demand with the supplied vehicle capacities.
use serde::{Deserialize, Serialize};

/// Passengers per vehicle. Values must be positive and finite.
/// Omit the default to leave unmatched vehicles unassessed.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleCapacity {
    /// Fallback for all modes, routes and trips.
    pub default: Option<f64>,
    /// Up to 4,096 overrides. Provide a default or at least one rule.
    #[serde(default)]
    pub rules: Vec<CapacityRule>,
}

/// Each key can appear at most once. Specificity from highest to lowest
/// is trip, route and direction, whole route, mode, then default.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CapacityRule {
    /// Mode across all feeds, using the transit mode names in [crate::Limits].
    Mode {
        /// Uppercase name such as `BUS`.
        mode: String,
        /// Passengers per vehicle.
        capacity: f64,
    },
    /// A route within one feed, optionally narrowed to a direction.
    Route {
        /// Feed namespace.
        feed: String,
        /// Feed-local route ID.
        route: String,
        /// 0 or 1. Omission matches all directions, including unknown.
        direction: Option<u8>,
        /// Passengers per vehicle.
        capacity: f64,
    },
    /// The trip or frequency template within one feed, on every service date.
    Trip {
        /// Feed namespace.
        feed: String,
        /// Feed-local trip ID.
        trip: String,
        /// Passengers per vehicle.
        capacity: f64,
    },
}

/// Comparison for one occupied run segment. A pooled headway can have a
/// nominal capacity but never has a single-vehicle factor or excess.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Occupancy {
    /// Passenger capacity of one vehicle, if a rule matched.
    pub capacity: Option<f64>,
    /// Assigned load divided by capacity for an identifiable run.
    pub load_factor: Option<f64>,
    /// Positive part of load minus capacity, in passengers.
    pub excess: Option<f64>,
}

/// Counts of occupied run segments. Assessed, missing and pooled are
/// disjoint. A single passenger may occupy many segments.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Crowding {
    /// Exact runs with known capacity, counted once per occupied segment.
    pub assessed: u64,
    /// Subset of assessed segments with strictly more riders than places.
    pub over_capacity: u64,
    /// Occupied segments of exact runs without a matching capacity.
    pub missing_capacity: u64,
    /// Occupied segments of pooled headway templates, regardless of rules.
    pub pooled: u64,
    /// Highest factor among assessed segments, absent when there were none.
    pub peak_load_factor: Option<f64>,
}
