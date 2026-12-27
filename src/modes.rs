//! Mode vocabulary adapted from VIGO 1.1.0 common.rs.
//! Copyright 2026 VIGO contributors. Apache-2.0, see licenses/vigo.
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

/// A street projection. A straight connector may cross a wall, water
/// or inaccessible land, even for points close to the network.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Projection {
    pub street: Coordinate,
    pub gap_m: f64,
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
        let matches =
            find_snap(&self.network, pts, 1600.0, mode.street()).map_err(|e| e.to_string())?;
        Ok(matches
            .into_iter()
            .map(|s| {
                s.map(|x| Projection {
                    street: Coordinate::new(x.lon, x.lat),
                    gap_m: x.distance_m,
                })
            })
            .collect())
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
