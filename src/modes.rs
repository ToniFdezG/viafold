//! Mode vocabulary adapted from common.rs.
//! Modified for Viafold. Apache-2.0. Original attribution in licenses/journeys/NOTICE.
use crate::{Coordinate, Engine, Limits, location};
use serde::{Deserialize, Serialize};
use viafold_kernel::{Mode, TransitMode, find_snap};

/// Transit includes direct walks. Street modes have static travel times.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TravelMode {
    #[default]
    Transit,
    Walk,
    Drive,
    Bike,
}

impl TravelMode {
    pub(crate) fn street(self) -> Mode {
        match self {
            Self::Transit | Self::Walk => Mode::Walk,
            Self::Bike => Mode::Bicycle,
            Self::Drive => Mode::Car,
        }
    }

    pub(crate) fn check(self, limits: &Limits) -> Result<(), String> {
        limits.validate()?;
        if self != Self::Transit && limits.adjacent_days {
            return Err("adjacent_days requires transit routing".into());
        }
        if self != Self::Transit && limits.route_filter.is_some() {
            return Err("route_filter requires transit routing".into());
        }
        if self != Self::Transit && limits.transit_modes.is_some() {
            return Err("transit_modes requires transit routing".into());
        }
        Ok(())
    }
}

impl Limits {
    pub(crate) fn services(&self) -> Result<Vec<TransitMode>, String> {
        let Some(names) = &self.transit_modes else {
            return Ok(TransitMode::ALL.to_vec());
        };
        let mut out = Vec::new();
        if names.is_empty() {
            return Err("select at least one transit mode".into());
        }
        for name in names {
            let item = TransitMode::from_name(name).ok_or("unknown transit mode")?;
            if out.contains(&item) {
                return Err("duplicate transit mode".into());
            }
            out.push(item);
        }
        Ok(out)
    }
}

/// A GTFS route in a specific feed. A colon in a local ID has no special meaning.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RouteKey {
    /// Namespace shown in the graph inventory.
    pub feed: String,
    /// Original GTFS route_id, not a short name.
    pub route: String,
}

/// Restrict riding to the named routes or exclude them. Lists require
/// 1..=256 distinct feed and route pairs. A direct walk remains eligible.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteFilter {
    /// Only these lines are eligible.
    Include(Vec<RouteKey>),
    /// All lines except these remain eligible.
    Exclude(Vec<RouteKey>),
}

impl RouteFilter {
    pub(crate) fn resolve(
        &self,
        layer: &viafold_kernel::TransitLayer,
    ) -> Result<viafold_kernel::RouteSelection, String> {
        let (Self::Include(list) | Self::Exclude(list)) = self;
        if !(1..=viafold_kernel::RouteSelection::MAX_KEYS).contains(&list.len()) {
            return Err("route_filter requires 1..256 feed and route pairs".into());
        }
        let keys: Vec<_> = list
            .iter()
            .map(|k| (k.feed.as_str(), k.route.as_str()))
            .collect();
        match self {
            Self::Include(_) => layer.include_routes(&keys),
            Self::Exclude(_) => layer.exclude_routes(&keys),
        }
    }
}

/// A street projection. A straight connector may cross a wall, water
/// or inaccessible land, even for points close to the network.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Projection {
    pub street: Coordinate,
    pub gap_m: f64,
    /// Standalone off-street walking cost in milliseconds. Zero when
    /// the journey uses a mapped entrance directly. Absent on untimed
    /// projections and sampled surfaces.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector_ms: Option<u32>,
    /// The chosen leg starts or ends at the exact GTFS entrance. In this
    /// case street and gap_m describe only the unused street projection.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub at_entrance: bool,
}

/// Inspect endpoint projections before routing a large set of points.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapRequest {
    #[serde(default)]
    pub mode: TravelMode,
    pub points: Vec<Coordinate>,
}

impl Engine {
    /// Return a projection or None for every input, preserving duplicates.
    pub fn snap(&self, q: &SnapRequest) -> Result<Vec<Option<Projection>>, String> {
        if q.points.is_empty() || q.points.len() > 4096 {
            return Err("expected 1..4096 points".into());
        }
        let pts = q
            .points
            .iter()
            .map(location)
            .collect::<Result<Vec<_>, _>>()?;
        self.projections(&pts, q.mode)
    }

    pub(crate) fn projections(
        &self,
        pts: &[(f64, f64)],
        mode: TravelMode,
    ) -> Result<Vec<Option<Projection>>, String> {
        self.project(pts, mode, None)
    }

    pub(crate) fn timed_projections(
        &self,
        pts: &[(f64, f64)],
        mode: TravelMode,
        walk_kmh: f64,
        walk_intersections: bool,
    ) -> Result<Vec<Option<Projection>>, String> {
        let precise = mode.street() == Mode::Walk && walk_intersections;
        self.project(pts, mode, Some((walk_kmh, precise)))
    }

    fn project(
        &self,
        pts: &[(f64, f64)],
        mode: TravelMode,
        timing: Option<(f64, bool)>,
    ) -> Result<Vec<Option<Projection>>, String> {
        let matches =
            find_snap(&self.network, pts, 1600.0, mode.street()).map_err(|e| e.to_string())?;
        matches
            .into_iter()
            .map(|s| {
                s.map(|x| {
                    let connector_ms = timing
                        .map(|(kmh, precise)| x.connector_ms(kmh, precise))
                        .transpose()
                        .map_err(|e| e.to_string())?;
                    Ok(Projection {
                        street: Coordinate::new(x.lon, x.lat),
                        gap_m: x.distance_m,
                        connector_ms,
                        at_entrance: false,
                    })
                })
                .transpose()
            })
            .collect()
    }

    pub(crate) fn permitted(
        &self,
        pts: &[(f64, f64)],
        mode: TravelMode,
        limits: &Limits,
    ) -> Result<Option<Vec<bool>>, String> {
        limits
            .max_snap_m
            .map(|max| {
                self.projections(pts, mode).map(|p| {
                    p.iter()
                        .map(|s| s.is_some_and(|v| v.gap_m <= max))
                        .collect()
                })
            })
            .transpose()
    }
}
