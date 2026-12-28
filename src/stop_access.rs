//! Directional street access to GTFS platforms, without scanning a timetable.
use crate::{CancelToken, Coordinate, Engine, Limits, Projection, TravelMode, location};
use serde::{Deserialize, Serialize};
use viafold_kernel::{StopWalkParams, stop_walks};

/// Travel direction on the street and station networks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopDirection {
    /// Walk from the point to a platform before boarding.
    #[default]
    ToStops,
    /// Walk from a platform to the point after alighting.
    FromStops,
}

fn default_minutes() -> u32 {
    Limits::default().walk_minutes
}
fn default_stairs() -> f64 {
    crate::RoutePolicy::default().stairs_time_factor
}
fn default_speed() -> f64 {
    Limits::default().walk_kmh
}
fn default_results() -> usize {
    100
}

/// Reach stops on foot. Only the graph's built access profile applies.
/// No service date, waiting time or boarding permission is assumed.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopAccessRequest {
    /// WGS84 longitude, latitude.
    pub point: Coordinate,
    #[serde(default)]
    pub direction: StopDirection,
    /// Inclusive limit per walk, 1..=240 minutes.
    #[serde(default = "default_minutes")]
    pub walk_minutes: u32,
    /// Walking speed, 0.1..=12 km/h.
    #[serde(default = "default_speed")]
    pub walk_kmh: f64,
    /// Time model for GTFS station pathways.
    #[serde(default)]
    pub pathway_timing: crate::PathwayTiming,
    /// Also consider walking directly on mapped pathways at exact GTFS entrance coordinates.
    #[serde(default)]
    pub exact_entrances: bool,
    /// Include turns and signal costs as in detailed routing.
    #[serde(default)]
    pub walk_intersections: bool,
    /// Time multiplier for fixed OSM steps on the way to or from a stop.
    #[serde(default = "default_stairs")]
    pub stairs_time_factor: f64,
    /// Time to enter or leave an unmapped dedicated subway stop.
    #[serde(default)]
    pub subway_access_s: u16,
    /// Use the same OSM allowance waiver as the route policy.
    #[serde(default)]
    pub osm_boarding_links: bool,
    /// Reject a street projection farther away than this many metres.
    #[serde(default)]
    pub max_snap_m: Option<f64>,
    /// Return the first 1..=4096 matches, default 100. Never limits search.
    #[serde(default = "default_results")]
    pub max_results: usize,
}

impl StopAccessRequest {
    /// Search for boarding stops using the default walking policy.
    pub fn new(point: Coordinate) -> Self {
        Self {
            point,
            direction: StopDirection::default(),
            walk_minutes: default_minutes(),
            walk_kmh: default_speed(),
            pathway_timing: Default::default(),
            exact_entrances: false,
            walk_intersections: false,
            stairs_time_factor: default_stairs(),
            subway_access_s: 0,
            osm_boarding_links: false,
            max_snap_m: None,
            max_results: default_results(),
        }
    }
}

/// Whether the request could search the street network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopAccessStatus {
    /// A valid projection. There may be no platforms within the time budget.
    Connected,
    /// No eligible street within the engine's search radius.
    Unlinked,
    /// The projection exceeded the supplied maximum distance.
    BeyondLimit,
}

/// One reachable stop on a transit pattern.
#[derive(Clone, Debug, Serialize)]
pub struct AccessibleStop<'a> {
    /// GTFS namespace. The local ID may contain further colons.
    pub feed: &'a str,
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub point: Coordinate,
    /// Total walk and station time used by the detailed search.
    pub seconds: u32,
    /// Portion of seconds due to subway_access_s. Do not add it again.
    pub allowance_s: u32,
    /// The station has mapped pathways, possibly unused on this walk.
    pub mapped_station: bool,
    /// This stop uses a pathway directly from or to the input point.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub at_entrance: bool,
    /// Effective GTFS declaration, including inheritance. None means unknown.
    pub wheelchair_boarding: Option<bool>,
}

/// Results ordered by time then scoped GTFS stop ID in UTF-8 byte order.
#[derive(Clone, Debug, Serialize)]
pub struct StopAccess<'a> {
    pub status: StopAccessStatus,
    pub direction: StopDirection,
    /// The straight connector is unverified, as in a detailed route.
    pub snap: Option<Projection>,
    /// Total count before applying max_results.
    pub matched: usize,
    pub truncated: bool,
    pub stops: Vec<AccessibleStop<'a>>,
}

impl Engine {
    /// List platform walks on the same streets used by journeys.
    /// Invalid inputs and graphs without a transit layer return errors.
    pub fn stop_access(&self, q: &StopAccessRequest) -> Result<StopAccess<'_>, String> {
        self.stop_access_with_cancel(q, &CancelToken::new())
    }

    /// As [stop_access](Self::stop_access), with cooperative cancellation.
    pub fn stop_access_with_cancel(
        &self,
        q: &StopAccessRequest,
        cancel: &CancelToken,
    ) -> Result<StopAccess<'_>, String> {
        cancel.check().map_err(|e| e.to_string())?;
        let point = location(&q.point)?;
        if !(1..=4096).contains(&q.max_results) {
            return Err("expected max_results in 1..4096".into());
        }
        let limits = Limits {
            walk_minutes: q.walk_minutes,
            trip_minutes: q.walk_minutes,
            walk_kmh: q.walk_kmh,
            max_snap_m: q.max_snap_m,
            ..Limits::default()
        };
        limits.validate()?;
        self.network
            .check_stair_time_factor(q.stairs_time_factor)
            .map_err(|e| e.to_string())?;
        self.network
            .transit()
            .ok_or("stop access requires a transit network")?;
        let snap =
            self.timed_projections(&[point], TravelMode::Walk, q.walk_kmh, q.walk_intersections)?
                [0];
        let status = match snap {
            None => StopAccessStatus::Unlinked,
            Some(s) if q.max_snap_m.is_some_and(|max| s.gap_m > max) => {
                StopAccessStatus::BeyondLimit
            }
            Some(_) => StopAccessStatus::Connected,
        };
        let mut result = StopAccess {
            status,
            direction: q.direction,
            snap,
            matched: 0,
            truncated: false,
            stops: Vec::new(),
        };
        if status != StopAccessStatus::Connected {
            return Ok(result);
        }
        let search = StopWalkParams {
            reverse: q.direction == StopDirection::FromStops,
            walk_minutes: q.walk_minutes,
            walk_kmh: q.walk_kmh,
            pathway_timing: q.pathway_timing.into(),
            exact_entrances: q.exact_entrances,
            walk_intersections: q.walk_intersections,
            stairs_time_factor: q.stairs_time_factor,
            subway_access_s: q.subway_access_s,
            osm_boarding_links: q.osm_boarding_links,
            max_results: q.max_results,
            cancel: cancel.clone(),
        };
        let reached = stop_walks(&self.network, point, &search).map_err(|e| e.to_string())?;
        result.matched = reached.matched;
        result.truncated = result.matched > reached.stops.len();
        result.stops.reserve(reached.stops.len());
        for stop in reached.stops {
            let (feed, id) = stop
                .id
                .split_once(':')
                .ok_or("stop without feed namespace")?;
            result.stops.push(AccessibleStop {
                feed,
                id,
                name: stop.name,
                point: Coordinate::new(stop.longitude, stop.latitude),
                seconds: stop.seconds,
                allowance_s: stop.allowance_s,
                mapped_station: stop.mapped_station,
                at_entrance: stop.at_entrance,
                wheelchair_boarding: stop.wheelchair_boarding,
            });
        }
        cancel.check().map_err(|e| e.to_string())?;
        Ok(result)
    }
}
