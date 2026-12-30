// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Isochrones.
//!
//! Polygon isochrones (`polygon_output = TRUE` in the packages) are made in
//! two steps, both here: a travel-time *surface* from each origin to the
//! cells of a Web Mercator grid covering the network (R5's
//! `TravelTimeSurfaceTask`; [`street_travel_time_surface`],
//! [`transit_travel_time_surface`]), then the band of each cutoff traced
//! over the surface by marching squares and grouped into polygons with
//! holes, as the R package isoband does ([`isochrone_polygons`]).
//! The surface is R5's, value for value; the rings are isoband's, vertex
//! for vertex and in the order isoband gives them on the platform (it
//! depends on the C++ standard library isoband is built with; see
//! [`isochrone_polygons`]). Repairing the polygons with
//! `sf::st_make_valid()`, which on longitude/latitude data rebuilds them
//! with s2 (snapping to 1e-7 degrees), is not done here: the R package
//! applies it, other callers get isoband's polygons.
//!
//! Line isochrones (`polygon_output = FALSE`) are the street edges reached
//! from each origin, banded by cutoff: [`street_edges`] lists the edges and
//! the centroid to route to on each, a travel-time matrix to those
//! centroids gives the times, and [`isochrone_lines`] bands and orders them.

mod edges;
mod grid;
mod isoband;
mod layers;
pub(crate) mod linkage;
mod separate;
#[cfg(test)]
mod surface_tests;

pub(crate) use edges::street_edges;
pub use edges::{isochrone_lines, IsochroneLine, StreetEdges};
pub use grid::WebMercatorGrid;
pub use isoband::CxxLibrary;
pub use separate::Polygon;

use self::layers::Layers;
use crate::street::router::{Mode, RouteParams, StreetRows};
use crate::street::StreetNetwork;
use crate::transit::matrix::TransitData;
use crate::transit::matrix::{check_percentiles, Query};
use crate::transit::raptor::UNREACHED;
use crate::{RouteError, TransitLayer, TransitParams};

/// Travel times from each origin to every cell of a Web Mercator grid, in
/// whole minutes at each percentile:
/// `i32::MAX` where a cell is not
/// reached. The minutes are not capped at the trip limit: a street time
/// includes the partial edges at both ends and may pass it.
#[derive(Debug, Clone)]
pub struct TravelTimeSurface {
    grid: WebMercatorGrid,
    layers: Layers,
    n_origins: usize,
    /// Values in origin, distinct sample rank and cell order.
    minutes: Vec<i32>,
}

// Equality describes what a caller can read. Different draw counts
// can store the same minute grids with different numbers of layers.
impl PartialEq for TravelTimeSurface {
    fn eq(&self, other: &Self) -> bool {
        self.grid == other.grid
            && self.n_origins == other.n_origins
            && self.percentiles() == other.percentiles()
            && (0..self.n_origins).all(|i| {
                (0..self.percentiles().len()).all(|k| self.minutes(i, k) == other.minutes(i, k))
            })
    }
}
impl Eq for TravelTimeSurface {}

impl TravelTimeSurface {
    /// The grid of the cells.
    pub fn grid(&self) -> &WebMercatorGrid {
        &self.grid
    }

    /// The percentiles, ascending, including repeated labels.
    /// Percentiles selecting the same sample share a read-only grid.
    pub fn percentiles(&self) -> &[i32] {
        &self.layers.percentiles
    }

    /// Number of origins.
    pub fn n_origins(&self) -> usize {
        self.n_origins
    }

    /// Minutes from `origin` to every cell at the `k`-th percentile, cell by
    /// cell (row by row from the north-west; see
    /// [`WebMercatorGrid::cell_center`]); `i32::MAX` where unreached.
    /// Panics when an index is out of range.
    pub fn minutes(&self, origin: usize, k: usize) -> &[i32] {
        assert!(
            origin < self.n_origins && k < self.percentiles().len(),
            "({origin}, {k}) is out of range"
        );
        let n = self.grid.n_cells();
        let at = self.layers.index(origin, k) * n;
        &self.minutes[at..at + n]
    }
}

/// The work of [`crate::street_travel_time_surface`].
pub(crate) fn street_travel_time_surface(
    net: &StreetNetwork,
    origins: &[(f64, f64)],
    mode: Mode,
    params: &RouteParams,
    percentiles: &[i32],
    zoom: i32,
) -> Result<TravelTimeSurface, RouteError> {
    check_percentiles(percentiles).map_err(RouteError::Invalid)?;
    params.validate()?;
    no_scenario(&params.scenario)?;
    let grid = WebMercatorGrid::for_street(net, zoom)?;
    let layers = Layers::new(percentiles, 1);
    let links = linkage::grid_links(net, &grid, mode, params.n_threads, &params.cancel)?;
    let minutes = StreetRows::new(net, mode, params)?.seconds(
        origins,
        &links,
        grid.n_cells(),
        UNREACHED,
        |row, j, seconds| row[j] = seconds / 60,
    )?;
    Ok(TravelTimeSurface {
        grid,
        layers,
        n_origins: origins.len(),
        minutes,
    })
}

/// Travel-time surfaces take no scenario: an error for one that changes
/// anything.
fn no_scenario(s: &crate::Scenario) -> Result<(), RouteError> {
    if s.is_unchanged() {
        Ok(())
    } else {
        Err(RouteError::Invalid(
            "travel-time surfaces take no scenario: isochrone() has no new_carspeeds, \
             carspeed_scale or new_lts"
                .into(),
        ))
    }
}

/// The work of [`crate::transit_travel_time_surface`].
pub(crate) fn transit_travel_time_surface(
    net: &StreetNetwork,
    layer: &TransitLayer,
    data: &TransitData,
    origins: &[(f64, f64)],
    p: &TransitParams,
    zoom: i32,
) -> Result<TravelTimeSurface, RouteError> {
    no_scenario(&p.scenario)?;
    let grid = WebMercatorGrid::for_street(net, zoom)?;
    let q = Query::new_grid(net, layer, data, &grid, origins.len(), p)?;
    let layers = Layers::new(&p.percentiles, p.samples(layer));
    let n = grid.n_cells();
    let width = layers.width(n)?;
    let minutes = p
        .rows(origins.len())
        .fill(width, UNREACHED, |i, scratch, row| {
            q.route_origin(origins[i], scratch, |j, times| {
                layers.record(row, n, j, times)
            })?;
            Ok(())
        })?;
    Ok(TravelTimeSurface {
        grid,
        layers,
        n_origins: origins.len(),
        minutes,
    })
}

/// The cutoffs of isochrones: distinct, ascending and without
/// the 0. They must be finite and at least 0, and one must be
/// above 0; [`RouteError::Invalid`] otherwise.
pub fn isochrone_cutoffs(cutoffs: &[f64]) -> Result<Vec<f64>, RouteError> {
    if cutoffs.is_empty() {
        return Err(RouteError::Invalid(
            "cutoffs must have at least one value".into(),
        ));
    }
    if let Some(c) = cutoffs.iter().find(|c| !c.is_finite() || **c < 0.0) {
        return Err(RouteError::Invalid(format!(
            "cutoffs must be finite and at least 0, got {c}"
        )));
    }
    let mut out: Vec<f64> = cutoffs.iter().copied().filter(|&c| c > 0.0).collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    if out.is_empty() {
        return Err(RouteError::Invalid(
            "cutoffs must contain at least one value greater than 0".into(),
        ));
    }
    Ok(out)
}

/// The trip limit of isochrones, derived from the cutoffs (not from a
/// `max_trip_duration`): the largest cutoff, its minutes
/// truncated. Line isochrones route with it; polygon isochrones with it
/// plus 10. Errors as [`isochrone_cutoffs`], and when it does not fit an
/// `i32`.
pub fn isochrone_trip_limit(cutoffs: &[f64]) -> Result<i32, RouteError> {
    let top = *isochrone_cutoffs(cutoffs)?
        .last()
        .expect("at least one cutoff");
    if top >= 2_147_483_648.0 {
        return Err(RouteError::Invalid(format!(
            "the largest cutoff ({top}) is too large"
        )));
    }
    Ok(top as i32)
}

/// One polygon isochrone: the area reached from origin `origin` within
/// `isochrone` minutes at percentile `percentile`, as a multipolygon in
/// `[lon, lat]` degrees (empty when nothing is reached).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct IsochronePolygon {
    /// Index of the origin.
    pub origin: usize,
    /// The travel-time percentile.
    pub percentile: i32,
    /// The cutoff, minutes.
    pub isochrone: f64,
    /// The polygons, each a shell followed by its holes, every ring closed;
    /// as isoband's `separate_polygons()` makes them (shells as traced,
    /// holes reversed), before any repair (`sf::st_make_valid()`).
    pub polygons: Vec<Polygon>,
}

/// The longitude of a Web Mercator pixel coordinate.
fn pixel_to_lon(px: f64, zoom: i32) -> f64 {
    px / 256.0 / 2f64.powi(zoom) * 360.0 - 180.0
}

/// The latitude of a Web Mercator pixel coordinate.
fn pixel_to_lat(px: f64, zoom: i32) -> f64 {
    use std::f64::consts::PI;
    (PI - px / 256.0 / 2f64.powi(zoom) * 2.0 * PI).sinh().atan() * 180.0 / PI
}

/// Polygon isochrones from a travel-time surface: for each origin, each percentile and
/// each cutoff, the cells reached in less than the cutoff, traced by
/// isoband's marching squares over the cell centres (`isoband::isobands()`
/// from 0 to the cutoff), converted to longitude and latitude and grouped
/// into polygons with holes (`isoband::iso_to_sfg()`).
///
/// `cutoffs` are checked by [`isochrone_cutoffs`]. Every (origin,
/// percentile, cutoff) gets one result, ordered by origin, percentile
/// (ascending) and cutoff (descending).
/// [`RouteError::Invalid`] for bad cutoffs, and where isoband stops: two
/// rings whose relation it cannot decide.
///
/// The order of the rings in each band and the vertex each ring starts at
/// are those isoband gives where this crate runs: isoband walks a C++ hash
/// table, whose order is that of the C++ standard library it was built
/// with, libc++ on macOS and libstdc++ on Linux and Windows. This function
/// follows the target it is compiled for (libc++ on Apple targets and on
/// WebAssembly, libstdc++ elsewhere), so on each platform the polygons are
/// those the R package isoband makes there.
pub fn isochrone_polygons(
    surface: &TravelTimeSurface,
    cutoffs: &[f64],
) -> Result<Vec<IsochronePolygon>, RouteError> {
    isochrone_polygons_in(surface, cutoffs, CxxLibrary::NATIVE)
}

/// [`isochrone_polygons`] with the rings in the order isoband gives them
/// when built with `lib` (exposed through `crate::unstable`).
pub(crate) fn isochrone_polygons_in(
    surface: &TravelTimeSurface,
    cutoffs: &[f64],
    lib: CxxLibrary,
) -> Result<Vec<IsochronePolygon>, RouteError> {
    let cutoffs = isochrone_cutoffs(cutoffs)?;
    let g = surface.grid;
    // cell centres: west + 1..=width - 0.5, north + 1..=height - 0.5
    let x: Vec<f64> = (1..=g.width())
        .map(|i| f64::from(g.west() + i) - 0.5)
        .collect();
    let y: Vec<f64> = (1..=g.height())
        .map(|i| f64::from(g.north() + i) - 0.5)
        .collect();
    let mut out: Vec<IsochronePolygon> = Vec::new();
    let mut z = Vec::with_capacity(g.n_cells());
    for origin in 0..surface.n_origins {
        for (k, &percentile) in surface.percentiles().iter().enumerate() {
            if surface.layers.repeats(k) {
                // Same input grid and cutoffs as the preceding percentile.
                let start = out.len() - cutoffs.len();
                out.extend_from_within(start..);
                for item in &mut out[start + cutoffs.len()..] {
                    item.percentile = percentile;
                }
                continue;
            }
            z.clear();
            z.extend(surface.minutes(origin, k).iter().map(|&m| f64::from(m)));
            let mut bander = isoband::Isobander::new(
                isoband::Grid {
                    x: &x,
                    y: &y,
                    z: &z,
                },
                lib,
            )
            .map_err(RouteError::Invalid)?;
            // isoband computes the bands in the order given (ascending); the
            // rows go out descending
            let mut bands = Vec::with_capacity(cutoffs.len());
            for &c in &cutoffs {
                let rings: Vec<isoband::Ring> = bander
                    .band(c)
                    .into_iter()
                    .map(|ring| {
                        ring.into_iter()
                            .map(|[px, py]| {
                                [pixel_to_lon(px, g.zoom()), pixel_to_lat(py, g.zoom())]
                            })
                            .collect()
                    })
                    .collect();
                let polygons = separate::separate_polygons(rings).map_err(RouteError::Invalid)?;
                bands.push(IsochronePolygon {
                    origin,
                    percentile,
                    isochrone: c,
                    polygons,
                });
            }
            bands.reverse();
            out.extend(bands);
        }
    }
    Ok(out)
}
