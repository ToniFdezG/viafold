//! Network isochrones. Keep polygon shells and holes separate and emit
//! unprojected GeoJSON positions in longitude, latitude order.
use crate::{Coordinate, Engine, Limits, Projection, Sampling, TravelMode, location};
use serde::{Deserialize, Serialize};
use viafold_kernel::{
    Polygon, WebMercatorGrid, isochrone_polygons, street_travel_time_surface,
    transit_travel_time_surface,
};

fn default_zoom() -> i32 {
    10
}

/// Travel times from one origin, sampled on the street network's grid.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReachRequest {
    /// Transit or a single street mode.
    #[serde(default)]
    pub mode: TravelMode,
    /// Date YYYYMMDD.
    pub date: u32,
    /// Seconds since midnight. Beginning of the departure window.
    pub at_s: u32,
    /// Departure location.
    pub origin: Coordinate,
    /// One to twelve cumulative cutoffs, in whole minutes.
    pub cutoffs: Vec<u32>,
    /// Web Mercator zoom 9 to 12, default 10.
    #[serde(default = "default_zoom")]
    pub zoom: i32,
    /// Time, speed, resource and origin snap limits.
    #[serde(default)]
    pub limits: Limits,
    /// Sampling across the requested departure window.
    #[serde(default)]
    pub sampling: Sampling,
}

/// A reusable GeoJSON layer plus the sampling and origin diagnostics.
#[derive(Debug, Serialize)]
pub struct Reach {
    pub snap: Projection,
    pub zoom: i32,
    pub width: i32,
    pub height: i32,
    pub collection: FeatureCollection,
}

/// GeoJSON collection in longitude, latitude order.
#[derive(Debug, Serialize)]
pub struct FeatureCollection {
    #[serde(rename = "type")]
    kind: &'static str,
    pub features: Vec<Feature>,
}

/// A cumulative time contour. Empty areas have null geometry.
#[derive(Debug, Serialize)]
pub struct Feature {
    #[serde(rename = "type")]
    kind: &'static str,
    pub geometry: Option<MultiPolygon>,
    pub properties: Band,
}

/// Search parameters retained with each feature after export.
#[derive(Debug, Serialize)]
pub struct Band {
    pub mode: TravelMode,
    pub date: u32,
    pub departure_s: u32,
    pub percentile: i32,
    pub cutoff_minutes: u32,
    /// Traced rings consisting only of retraced edges or points.
    pub collapsed_rings: usize,
    pub zoom: i32,
}

/// Shells wind counterclockwise, holes clockwise.
#[derive(Debug, Serialize)]
pub struct MultiPolygon {
    #[serde(rename = "type")]
    kind: &'static str,
    pub coordinates: Vec<Polygon>,
}

// Along a plateau exactly at the cutoff, marching squares can follow
// an edge and immediately retrace it. Cancel those zero-area spurs in
// place without moving the contour or perturbing its travel-time threshold.
fn clean_ring(ring: &mut Vec<[f64; 2]>) {
    let mut n = 0;
    for i in 0..ring.len() {
        let p = ring[i];
        if n > 0 && ring[n - 1] == p {
            continue;
        }
        if n > 1 && ring[n - 2] == p {
            n -= 1;
            continue;
        }
        ring[n] = p;
        n += 1;
    }
    let mut start = 0;
    while n >= start + 3 && ring[start + 1] == ring[n - 2] {
        start += 1;
        n -= 1;
    }
    ring.copy_within(start..n, 0);
    ring.truncate(n - start);
}

fn orient(polygon: &mut Polygon) -> Result<usize, String> {
    let before = polygon.len();
    for (i, ring) in polygon.iter_mut().enumerate() {
        if ring.is_empty() || ring.first() != ring.last() {
            return Err("unclosed contour, change zoom".into());
        }
        clean_ring(ring);
        if ring.len() < 4 {
            ring.clear();
            continue;
        }
        // Translate before summation to retain precision on tiny features.
        let [x, y] = ring[0];
        let area = ring
            .windows(2)
            .map(|p| (p[0][0] - x) * (p[1][1] - y) - (p[1][0] - x) * (p[0][1] - y))
            .sum::<f64>();
        if !area.is_finite() || area == 0. {
            return Err("degenerate contour, change zoom".into());
        }
        if (area > 0.) != (i == 0) {
            ring.reverse();
        }
    }
    if polygon.first().is_some_and(Vec::is_empty) && polygon.iter().any(|r| !r.is_empty()) {
        return Err("collapsed contour encloses a hole, change zoom".into());
    }
    polygon.retain(|r| !r.is_empty());
    Ok(before - polygon.len())
}

impl Engine {
    /// Compute one surface for all requested contours. The origin snap
    /// limit applies to the supplied point, not to generated cell centres.
    pub fn reach(&self, q: &ReachRequest) -> Result<Reach, String> {
        self.reach_with_cancel(q, &crate::CancelToken::new())
    }

    /// As [reach](Self::reach), with cancellation during surface routing
    /// and between contours. A polygon in progress can finish first.
    pub fn reach_with_cancel(
        &self,
        q: &ReachRequest,
        cancel: &crate::CancelToken,
    ) -> Result<Reach, String> {
        crate::checkpoint(cancel)?;
        let params = self.analysis(
            q.mode,
            &q.limits,
            crate::matrix::Samples {
                date: q.date,
                departures: &[q.at_s],
                sampling: &q.sampling,
            },
            1,
            cancel,
        )?;
        let mut cutoffs = q.cutoffs.clone();
        cutoffs.sort_unstable();
        let limit = if q.mode == TravelMode::Walk {
            q.limits.walk_minutes
        } else {
            q.limits.trip_minutes
        };
        if !(1..=12).contains(&cutoffs.len())
            || cutoffs.windows(2).any(|p| p[0] == p[1])
            || cutoffs.iter().any(|&v| v == 0 || v > limit)
        {
            return Err(
                "expected 1..12 distinct positive cutoffs within the mode's time limit".into(),
            );
        }
        let origins = [location(&q.origin)?];
        let snap =
            self.projections(&origins, q.mode)?[0].ok_or("origin has no street projection")?;
        if q.limits.max_snap_m.is_some_and(|max| snap.gap_m > max) {
            return Err("origin exceeds max_snap_m".into());
        }
        let grid = WebMercatorGrid::for_network(&params.view, q.zoom).map_err(|e| e.to_string())?;
        let cells = grid.n_cells();
        let np = q.sampling.percentiles.len();
        if cells > 1_048_576 || cells * np * cutoffs.len() > 8_388_608 {
            return Err("reduce zoom, percentiles or cutoffs to fit the reach grid budget".into());
        }
        let surface = match q.mode {
            TravelMode::Transit => {
                transit_travel_time_surface(&params.view, &origins, &params.transit, q.zoom)
            }
            street => street_travel_time_surface(
                &params.view,
                &origins,
                street.street(),
                &params.street,
                &params.transit.percentiles,
                q.zoom,
            ),
        }
        .map_err(|e| e.to_string())?;
        crate::checkpoint(cancel)?;
        let cutoffs = cutoffs.into_iter().map(f64::from).collect::<Vec<_>>();
        let mut features = Vec::with_capacity(np * cutoffs.len());
        for contour in isochrone_polygons(&surface, &cutoffs).map_err(|e| e.to_string())? {
            crate::checkpoint(cancel)?;
            let mut coordinates = contour.polygons;
            let mut collapsed_rings = 0;
            for polygon in &mut coordinates {
                collapsed_rings += orient(polygon)?;
            }
            coordinates.retain(|p| !p.is_empty());
            let geometry = (!coordinates.is_empty()).then_some(MultiPolygon {
                kind: "MultiPolygon",
                coordinates,
            });
            let properties = Band {
                mode: q.mode,
                date: q.date,
                departure_s: q.at_s,
                percentile: contour.percentile,
                cutoff_minutes: contour.isochrone as u32,
                collapsed_rings,
                zoom: q.zoom,
            };
            features.push(Feature {
                kind: "Feature",
                geometry,
                properties,
            });
        }
        crate::checkpoint(cancel)?;
        Ok(Reach {
            snap,
            zoom: grid.zoom(),
            width: grid.width(),
            height: grid.height(),
            collection: FeatureCollection {
                kind: "FeatureCollection",
                features,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn holes_are_not_converted_to_islands() {
        let shell = vec![[0., 0.], [0., 4.], [4., 4.], [4., 0.], [0., 0.]];
        let hole = vec![[1., 1.], [2., 1.], [2., 2.], [1., 2.], [1., 1.]];
        let mut p = vec![shell.clone(), hole.clone()];
        super::orient(&mut p).unwrap();
        assert_eq!(p[0].iter().rev().copied().collect::<Vec<_>>(), shell);
        assert_eq!(p[1].iter().rev().copied().collect::<Vec<_>>(), hole);
        let mut p = vec![
            shell.clone(),
            vec![[0., 0.]; 4],
            vec![[1., 1.], [2., 1.], [3., 1.], [2., 1.], [1., 1.]],
        ];
        assert_eq!(super::orient(&mut p).unwrap(), 2);
        assert_eq!(p.len(), 1);
        assert!(super::orient(&mut vec![vec![[0., 0.]; 4], shell]).is_err());
    }
}
