//! Inspect directions inside a station without routing along public streets.
use crate::Engine;
use serde::{Deserialize, Serialize};
use viafold_kernel::StationOptions;

fn standard_speed() -> f64 {
    StationOptions::default().walk_kmh
}

/// An ordered pair of GTFS stop IDs in one feed namespace.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationRequest {
    pub feed: String,
    pub from: String,
    pub to: String,
    #[serde(default = "standard_speed")]
    pub walk_kmh: f64,
    /// Time model for GTFS station pathways.
    #[serde(default)]
    pub pathway_timing: crate::PathwayTiming,
    #[serde(default)]
    pub step_free: bool,
    #[serde(default)]
    pub max_slope: Option<f64>,
    #[serde(default)]
    pub min_width_m: Option<f64>,
    #[serde(default)]
    pub max_distance_mm: Option<u64>,
}

/// A walk through the station graph, excluding street access and waiting.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct StationPath {
    pub seconds: u64,
    /// Null when any step lacks both a length and positioned endpoints.
    pub distance_mm: Option<u64>,
    pub steps: Vec<StationStep>,
}

/// Pathway evidence. Node IDs include the static feed prefix.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct StationStep {
    pub pathway: Option<String>,
    pub mode: u8,
    pub from: String,
    pub to: String,
    pub sign: String,
    pub seconds: u32,
    /// Unrounded elapsed milliseconds for a fractional station model.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_ms: Option<u64>,
    pub distance_mm: Option<u32>,
    pub positioned: bool,
    pub time_source: String,
    pub timed: bool,
    pub measured: bool,
    pub slope: Option<f64>,
    pub width_m: Option<f64>,
    pub stairs: Option<i32>,
}

impl Engine {
    /// Return the quickest admissible station path. Missing stop identifiers
    /// are errors. An absent permitted path returns None.
    pub fn station_path(&self, q: &StationRequest) -> Result<Option<StationPath>, String> {
        let layer = self.network.transit().ok_or("missing transit layer")?;
        let options = StationOptions {
            walk_kmh: q.walk_kmh,
            pathway_timing: q.pathway_timing.into(),
            step_free: q.step_free,
            max_slope: q.max_slope,
            min_width_m: q.min_width_m,
            max_distance_mm: q.max_distance_mm,
        };
        let path = layer
            .station_path(&q.feed, &q.from, &q.to, options)
            .map_err(|e| e.to_string())?;
        Ok(path.map(|p| StationPath {
            seconds: p.seconds,
            distance_mm: p
                .steps
                .iter()
                .all(|s| s.distance_known)
                .then_some(p.distance_mm),
            steps: p.steps.into_iter().map(StationStep::from).collect(),
        }))
    }
}

impl From<viafold_kernel::StationStep<'_>> for StationStep {
    fn from(s: viafold_kernel::StationStep<'_>) -> Self {
        Self {
            pathway: s.pathway.map(str::to_owned),
            mode: s.mode,
            from: s.from.to_owned(),
            to: s.to.to_owned(),
            sign: s.sign.to_owned(),
            seconds: s.seconds,
            duration_ms: s.duration_ms,
            distance_mm: s.distance_known.then_some(s.distance_mm),
            positioned: s.positioned,
            time_source: s.time_source.to_string(),
            timed: s.timed,
            measured: s.measured,
            slope: s.slope_known.then_some(s.slope),
            width_m: s.width_m,
            stairs: s.stairs,
        }
    }
}
