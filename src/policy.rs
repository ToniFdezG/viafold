//! Explicit passenger timing rules, independent of matrix sampling.
use serde::{Deserialize, Serialize};
use viafold_kernel::TimingPolicy;

/// How to fill a stop missing both clocks between two timed calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    /// Weight elapsed time by successive geodesic distances.
    #[default]
    Distance,
    /// Use a whole-second step per hop. The final hop takes the remainder.
    EqualStops,
}

/// Timing assumptions used in detailed routing. All limits are inclusive.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoutePolicy {
    /// Fill missing GTFS times, never change the published values.
    pub interpolation: Interpolation,
    /// Minimum scheduled wait after reaching the first boarding stop.
    pub board_slack_s: u16,
    /// Minimum scheduled wait before boarding each following vehicle.
    pub transfer_slack_s: u16,
    /// Street connection time per dedicated metro stop.
    pub subway_access_s: u16,
    /// Route walks with angle and traffic-signal delays. Verify selected
    /// transfer paths on the streets before accepting a connection.
    pub walk_intersections: bool,
    /// Time multiplier for fixed OSM steps, 1..=10. Leave at one for
    /// graphs built without step classification.
    pub stairs_time_factor: f64,
    /// Waive metro overhead for unambiguous nearby OSM boarding nodes.
    /// This does not verify physical station access.
    pub osm_boarding_links: bool,
    /// Set the direct walking limit independently of access and egress.
    /// A zero ceiling removes direct walks with positive durations.
    pub direct_walk_s: Option<u32>,
}

impl Default for RoutePolicy {
    fn default() -> Self {
        let p = TimingPolicy::default();
        Self {
            interpolation: Interpolation::Distance,
            board_slack_s: p.board_slack_s,
            transfer_slack_s: p.transfer_slack_s,
            subway_access_s: p.subway_access_s,
            walk_intersections: false,
            stairs_time_factor: p.stairs_time_factor,
            osm_boarding_links: false,
            direct_walk_s: None,
        }
    }
}

impl RoutePolicy {
    pub(crate) fn check_walk(
        &self,
        network: &viafold_kernel::Network,
        mode: crate::TravelMode,
    ) -> Result<(), String> {
        if self.stairs_time_factor == 1.0 {
            return Ok(());
        }
        if !matches!(mode, crate::TravelMode::Walk | crate::TravelMode::Transit) {
            return Err("stairs_time_factor requires walk or transit mode".into());
        }
        network
            .check_stair_time_factor(self.stairs_time_factor)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn timing(&self, allow_estimates: bool) -> TimingPolicy {
        TimingPolicy {
            allow_estimates,
            equal_stops: self.interpolation == Interpolation::EqualStops,
            board_slack_s: self.board_slack_s,
            transfer_slack_s: self.transfer_slack_s,
            subway_access_s: self.subway_access_s,
            walk_intersections: self.walk_intersections,
            stairs_time_factor: self.stairs_time_factor,
            osm_boarding_links: self.osm_boarding_links,
            direct_walk_s: self.direct_walk_s,
        }
    }
}
