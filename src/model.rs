//! Journey wire types adapted from common.rs and journey.rs.
//! Modified for Viafold. Apache-2.0. Original attribution in licenses/journeys/NOTICE.
//! Viafold keeps only supported evidence types and uses binary64 coordinates.
use serde::{Deserialize, Serialize};

/// WGS84 longitude and latitude. Query entry points check the bounds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Coordinate([f64; 2]);

impl Coordinate {
    pub const fn new(longitude: f64, latitude: f64) -> Self {
        Self([longitude, latitude])
    }
    pub const fn longitude(self) -> f64 {
        self.0[0]
    }
    pub const fn latitude(self) -> f64 {
        self.0[1]
    }
}

/// A feed-local identifier. The ID itself can contain colons.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Identifier {
    pub feed: Option<String>,
    pub id: String,
}

/// A GeoJSON line with at least two coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "LineString")]
pub struct LineString {
    pub coordinates: Vec<Coordinate>,
}

/// One way to make the trip. Clocks are service-day `HH:MM:SS` (hours may
/// exceed 23); durations are integer seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journey {
    /// Date anchoring every clock in this journey. Applies to all its legs.
    pub clock_date: String,
    pub departure_time: String,
    pub arrival_time: String,
    pub duration_seconds: i64,
    pub walking_seconds: Option<i64>,
    /// Off-vehicle gaps before boardings. Excludes through-service dwell time.
    pub waiting_seconds: Option<i64>,
    /// Vehicle time including on-board gaps between linked trips.
    pub riding_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driving_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycling_seconds: Option<i64>,
    pub boardings: u32,
    pub transfers: Option<u32>,
    pub legs: Vec<Leg>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Leg {
    Walk(Box<StreetLeg>),
    Bike(Box<StreetLeg>),
    Drive(Box<StreetLeg>),
    Transit(Box<TransitLeg>),
}

/// A place on a journey. A free coordinate has no `stop` or `name`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Endpoint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<Identifier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinate: Option<Coordinate>,
}

/// A walking or driving leg.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreetLeg {
    pub from: Endpoint,
    pub to: Endpoint,
    pub departure_time: Option<String>,
    pub arrival_time: Option<String>,
    pub duration_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_meters: Option<i64>,
    pub quality: StreetQuality,
    /// Directed station edges actually traversed, in journey order.
    /// Their durations are already included in the walking leg.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub station_steps: Vec<crate::StationStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_connector: Option<EndpointConnector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<LineString>,
}

/// A ride on one scheduled trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitLeg {
    /// Stay on the previous vehicle when this trip starts.
    #[serde(default)]
    pub stay_seated: bool,
    /// Gap before a through trip. Included in the journey's riding time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onboard_dwell_seconds: Option<i64>,
    pub from: Endpoint,
    pub to: Endpoint,
    pub departure_time: Option<String>,
    pub arrival_time: Option<String>,
    pub duration_seconds: Option<i64>,
    /// Length of the returned line, boarding to alighting stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_meters: Option<i64>,
    pub route: TransitRoute,
    pub trip: Option<Identifier>,
    pub service: Option<Identifier>,
    /// Date on which the selected vehicle began its GTFS service.
    pub service_date: Option<String>,
    /// Seconds from the query day origin to the vehicle's service day origin.
    /// Omitted for a vehicle on the anchor date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_offset_s: Option<i32>,
    pub direction_id: Option<String>,
    pub headsign: Option<String>,
    pub trip_short_name: Option<String>,
    pub quality: TransitQuality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_connector: Option<EndpointConnector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<LineString>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitRoute {
    pub id: Option<Identifier>,
    /// Short name, else long name.
    pub name: Option<String>,
    pub short_name: Option<String>,
    pub long_name: Option<String>,
    /// GTFS `route_color`, without `#`; empty when the feed gives none.
    pub color: Option<String>,
    /// GTFS `route_type`.
    #[serde(rename = "type")]
    pub route_type: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreetVerification {
    Verified,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleQuality {
    /// Modeled timetable times, not observed punctuality.
    Timetable,
    /// The source repeats times or bridges untimed stops.
    SourceTimeLimitations,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreetQuality {
    pub street_geometry: StreetVerification,
    /// Where the line came from: `osm`, `osm_and_station_path`, `gtfs_pathway`,
    /// `station_selection`, `unverified_transfer` or `unknown`. Treat other
    /// values as unverified.
    pub geometry_source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransitQuality {
    /// Declared vehicle accessibility, absent when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheelchair_accessible: Option<bool>,
    /// Effective declaration from the boarding platform or station.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheelchair_boarding: Option<bool>,
    /// Effective declaration from the alighting platform or station.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheelchair_alighting: Option<bool>,
    /// Quality of the boarding clock, before the schedule was filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<EventEvidence>,
    /// Quality of the alighting clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alight: Option<EventEvidence>,
    /// The boarding instant was calculated from a headway.
    #[serde(default)]
    pub expected_wait: bool,
    /// Applied wait rule for a headway estimate. Absent on scheduled rides
    /// and on journeys from older engines without this evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_wait: Option<crate::FrequencyWait>,
    /// Where the line came from: `gtfs_shape` (aligned to the feed's shape),
    /// `stop_sequence` (straight lines between stops) or `unknown`.
    pub geometry: String,
    pub schedule: ScheduleQuality,
}

/// The straight hop between a free coordinate and its street attachment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointConnector {
    /// `coordinate-snap`.
    pub source: String,
    pub street_path_verified: bool,
    pub distance_km: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<[Coordinate; 2]>,
}

/// Evidence about one relevant endpoint. An interpolation describes
/// the two-clock gap. A copied clock came from the other event at the stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEvidence {
    pub missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<crate::Interpolation>,
    pub approximate: bool,
    pub conditional: bool,
    pub scenario: bool,
    /// Set for a dated vehicle prediction, including propagated delays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub realtime: bool,
}
