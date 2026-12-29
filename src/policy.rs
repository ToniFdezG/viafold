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

/// Waiting assumption for a GTFS frequency without a fixed timetable.
/// Both choices are estimates and require the request to permit estimates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FrequencyWait {
    /// Half a headway, rounded down, starting no earlier than service opens.
    #[default]
    HalfHeadway,
    /// Reserve a whole headway after readiness, never board before opening
    /// or at or after the interval end. A planning assumption, not a guarantee.
    FullHeadway,
}

/// When to begin the passenger's transfer margin on a GTFS type 2 transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferSlackMode {
    /// Walk and margin may overlap the published minimum interval.
    #[default]
    AfterWalk,
    /// Wait for both the walk and the published minimum before adding the margin.
    AfterMinimum,
}

/// How to charge GTFS pathways in detailed routing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PathwayTiming {
    /// Round each link up and allow a second per untimed, unmeasured stair.
    #[default]
    PerStep,
    /// Use the walking speed, including count-only stairs in both directions.
    WalkSpeed,
    /// Reproduce the OTP 2.10 timing convention for comparison. Unmeasured
    /// descents and gates can take zero seconds. Assumes one level on an
    /// untimed lift without a declared span. See the station guide.
    Otp,
}

impl From<PathwayTiming> for viafold_kernel::PathwayTiming {
    fn from(value: PathwayTiming) -> Self {
        match value {
            PathwayTiming::PerStep => Self::PerStep,
            PathwayTiming::WalkSpeed => Self::WalkSpeed,
            PathwayTiming::Otp => Self::Otp,
        }
    }
}

/// Timing assumptions used in detailed routing. All limits are inclusive.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoutePolicy {
    /// Fill missing GTFS times, never change the published values.
    pub interpolation: Interpolation,
    /// Wait model for services without scheduled departures.
    pub frequency_wait: FrequencyWait,
    /// Minimum scheduled wait after reaching the first boarding stop.
    pub board_slack_s: u16,
    /// Minimum scheduled wait before boarding each following vehicle.
    pub transfer_slack_s: u16,
    /// How minimum transfer intervals interact with the margin.
    pub transfer_slack_mode: TransferSlackMode,
    /// Street connection time per dedicated metro stop.
    pub subway_access_s: u16,
    /// Route walks with angle and traffic-signal delays. Verify selected
    /// transfer paths on the streets before accepting a connection.
    pub walk_intersections: bool,
    /// Time multiplier for fixed OSM steps, 1..=10. Leave at one for
    /// graphs built without step classification.
    pub stairs_time_factor: f64,
    /// Clock for directed GTFS pathways.
    pub pathway_timing: PathwayTiming,
    /// Also consider walking directly on mapped pathways at exact GTFS entrance coordinates.
    pub exact_entrances: bool,
    /// In a fastest transit search, break ties on arrival time and
    /// boarding count by fewer seconds on foot. Off by default.
    pub prefer_less_walking: bool,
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
            frequency_wait: FrequencyWait::default(),
            board_slack_s: p.board_slack_s,
            transfer_slack_s: p.transfer_slack_s,
            transfer_slack_mode: TransferSlackMode::default(),
            subway_access_s: p.subway_access_s,
            walk_intersections: false,
            stairs_time_factor: p.stairs_time_factor,
            pathway_timing: Default::default(),
            exact_entrances: false,
            prefer_less_walking: false,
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
        if self.prefer_less_walking && mode != crate::TravelMode::Transit {
            return Err("prefer_less_walking requires transit mode".into());
        }
        if self.exact_entrances && mode != crate::TravelMode::Transit {
            return Err("exact_entrances requires transit mode".into());
        }
        if self.pathway_timing != PathwayTiming::PerStep
            && !matches!(mode, crate::TravelMode::Walk | crate::TravelMode::Transit)
        {
            return Err("pathway_timing requires walk or transit mode".into());
        }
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
            full_headway: self.frequency_wait == FrequencyWait::FullHeadway,
            board_slack_s: self.board_slack_s,
            transfer_slack_s: self.transfer_slack_s,
            slack_after_minimum: self.transfer_slack_mode == TransferSlackMode::AfterMinimum,
            subway_access_s: self.subway_access_s,
            walk_intersections: self.walk_intersections,
            stairs_time_factor: self.stairs_time_factor,
            pathway_timing: self.pathway_timing.into(),
            exact_entrances: self.exact_entrances,
            prefer_less_walking: self.prefer_less_walking,
            osm_boarding_links: self.osm_boarding_links,
            direct_walk_s: self.direct_walk_s,
        }
    }
}
