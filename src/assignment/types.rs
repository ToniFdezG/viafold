//! Weighted load on the fastest feasible journey for each demand record.
use super::{Crowding, Occupancy, VehicleCapacity};
use crate::{JourneyCell, JourneyMatrixRequest};
use serde::{Deserialize, Serialize};

/// Riders at one origin, destination and service clock. Indices start at zero.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Demand {
    /// Origin index in the query.
    pub origin: usize,
    /// Destination index in the query.
    pub destination: usize,
    /// Index into at_s, defaulting to zero.
    #[serde(default)]
    pub sample: usize,
    /// Positive, finite number of passengers. Fractions are allowed.
    pub passengers: f64,
}

/// All-or-nothing assignment. Each demand record contributes its full
/// weight once, even when records repeat the same pair or clock.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssignmentRequest {
    /// Transit journey policy and axes. The budget counts sparse records.
    pub query: JourneyMatrixRequest,
    /// Ordered sparse demand. Clocks denote separate groups of travelers.
    pub demand: Vec<Demand>,
    /// Emit the result for each demand record before the aggregate rows.
    #[serde(default)]
    pub by_pair: bool,
    /// Separate segments of individual departures or headway templates.
    #[serde(default)]
    pub by_trip: bool,
    /// Optional per-vehicle comparison. This never changes the chosen
    /// journeys. Route and network summaries work without `by_trip`.
    pub capacity: Option<VehicleCapacity>,
}

/// One output row. Strings borrow from the read-only timetable snapshot.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AssignmentRow<'a> {
    /// One input record, when enabled.
    Pair(PairLoad),
    /// Pattern segment, all selected trips combined.
    Segment(SegmentLoad<'a>),
    /// Optional breakdown by trip and vehicle departure.
    Trip(TripLoad<'a>),
    /// Passenger movements at one platform.
    Stop(StopLoad<'a>),
    /// One line and direction within one feed.
    Route(RouteLoad<'a>),
    /// Always the final row of a successful assignment.
    Summary(AssignmentSummary),
}

/// Times are per traveler. Walking includes access, transfers and egress.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PairLoad {
    /// Input demand record, zero based.
    pub index: usize,
    /// Input passenger weight.
    pub passengers: f64,
    /// Found, unreachable or estimates required. Zero boardings means direct.
    pub journey: JourneyCell,
    /// Time on a vehicle in seconds, including stay-seated dwell.
    pub riding_s: Option<u32>,
    /// Wait at initial and transfer boarding stops, in seconds.
    pub waiting_s: Option<u32>,
}

/// One occupied interval between successive calls, pooled over trips.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SegmentLoad<'a> {
    /// Scoped GTFS feed.
    pub feed: &'a str,
    /// GTFS route key within the feed.
    pub route: &'a str,
    /// Direction from trips.txt. Missing directions remain separate.
    pub direction: Option<u8>,
    /// GTFS service date that owns the pattern on this query clock.
    pub service_date: u32,
    /// Index within the selected snapshot, including adjacent calendars.
    pub pattern: u32,
    /// Zero-based stop position at the start of the segment.
    pub position: u32,
    /// Feed-local initial platform key.
    pub from: &'a str,
    /// Feed-local following platform key.
    pub to: &'a str,
    /// Passengers traveling between these consecutive calls.
    pub load: f64,
    /// Metres on the cut transit shape, if known.
    pub distance_m: Option<f64>,
}

/// Scheduled trips and exact frequencies have individual departures.
/// An expected headway pools loads by template and omits the clocks.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct TripLoad<'a> {
    /// Segment with load for just this run or template.
    #[serde(flatten)]
    pub segment: SegmentLoad<'a>,
    /// Feed-local trip ID. Some synthetic trips have no supplied ID.
    pub trip: Option<&'a str>,
    /// Schedule index within the snapshot pattern.
    pub schedule: u32,
    /// Original stop_sequence at the start, preserving repeated stops.
    pub from_sequence: u32,
    /// Original stop_sequence at the end.
    pub to_sequence: u32,
    /// First departure in seconds on the source service date.
    pub start_s: Option<i32>,
    /// Segment departure in seconds on that same service date.
    pub departure_s: Option<i32>,
    /// True for a pooled headway template without an exact run.
    pub expected: bool,
    /// Vehicle occupancy, present only for a capacity study.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occupancy: Option<Occupancy>,
}

/// Door movements. No alighting or reboarding when remaining on board.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct StopLoad<'a> {
    /// Feed key.
    pub feed: &'a str,
    /// Feed-local stop key.
    pub stop: &'a str,
    /// Ordinary boardings, including transfers.
    pub boardings: f64,
    /// Ordinary alightings, including transfers.
    pub alightings: f64,
    /// Passengers starting their transit journey here.
    pub first_boardings: f64,
    /// Passengers boarding after leaving another vehicle.
    pub transfers_in: f64,
}

/// Totals for one line and direction over the selected demand.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct RouteLoad<'a> {
    /// Feed key.
    pub feed: &'a str,
    /// Feed-local route ID.
    pub route: &'a str,
    /// Direction declaration where present.
    pub direction: Option<u8>,
    /// Ordinary boardings on this line.
    pub boardings: f64,
    /// Passengers remaining aboard from a previous trip.
    pub continuations: f64,
    /// Ride time including dwell at the start of a continuation.
    pub passenger_hours: f64,
    /// Null if any occupied segment lacks a distance.
    pub passenger_km: Option<f64>,
    /// Maximum pooled load of a single pattern segment. Ties use the
    /// lowest (pattern, position). This is not a single-vehicle peak.
    pub peak: SegmentLoad<'a>,
    /// Run-segment counts and maximum factor when capacity was requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crowding: Option<Crowding>,
}

/// Totals for the complete sparse request. The first four outcome groups
/// partition requested demand. Estimated passengers are a subset.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct AssignmentSummary {
    /// Sum of passenger weights.
    pub requested: f64,
    /// Passengers using at least one vehicle.
    pub transit: f64,
    /// Passengers walking directly.
    pub direct: f64,
    /// Demand with no feasible journey.
    pub unreachable: f64,
    /// Demand requiring a relaxation of the timing evidence policy.
    pub estimates_required: f64,
    /// Passengers assigned to a journey with at least one estimate.
    pub estimated: f64,
    /// All passengers boarding, including transfers.
    pub boardings: f64,
    /// All boardings after the first.
    pub transfers: f64,
    /// Time on board, including dwell at linked trip boundaries.
    pub passenger_hours: f64,
    /// Network-wide run-segment comparison when capacity was requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crowding: Option<Crowding>,
    /// Distance on transit. Null if any occupied interval is unmeasurable.
    pub passenger_km: Option<f64>,
}
