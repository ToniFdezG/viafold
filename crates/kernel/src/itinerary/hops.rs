// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The lines of rides: R5's `TripPattern.getHopGeometries` with
//! `saveShapes = true`. A pattern with a GTFS shape is cut along it at the
//! stops' locations, which R5 finds when it builds the network by
//! projecting each stop onto the shape in a local coordinate system
//! (`LocationIndexedLineInLocalCoordinateSystem`, JTS 1.18.1
//! `LocationIndexOfPoint`, the fraction kept as a `float`) and cuts with
//! JTS's `ExtractLineByLocation`; when the shape's points and the stop
//! times of the pattern's first trip all carry `shape_dist_traveled`, R5
//! locates the stops by those distances instead
//! ([`crate::transit::layer::cuts_by_distance`]). A pattern without a shape
//! gets straight lines between its stops' street vertices.
//!
//! The functions below are written for this project to behave as JTS
//! 1.18.1's `LinearLocation`, `LocationIndexOfPoint` and
//! `ExtractLineByLocation` do in the cases R5 exercises (see
//! `LICENSE-THIRD-PARTY`).

use super::geom::Line;
use crate::street::StreetNetwork;
use crate::transit::TransitLayer;

/// A JTS `LinearLocation` on a single line (component 0), normalized.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Loc {
    seg: usize,
    frac: f64,
}

impl Loc {
    /// `new LinearLocation(segmentIndex, segmentFraction)`.
    fn new(seg: i64, frac: f64) -> Loc {
        let mut seg = seg;
        let mut frac = frac.clamp(0.0, 1.0);
        if seg < 0 {
            seg = 0;
            frac = 0.0;
        }
        if frac == 1.0 {
            frac = 0.0;
            seg += 1;
        }
        Loc {
            seg: seg as usize,
            frac,
        }
    }

    fn is_vertex(&self) -> bool {
        self.frac <= 0.0 || self.frac >= 1.0
    }

    /// `compareLocationValues` against `(seg, frac)`.
    fn cmp_values(&self, seg: usize, frac: f64) -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        if self.seg < seg {
            return Less;
        }
        if self.seg > seg {
            return Greater;
        }
        if self.frac < frac {
            return Less;
        }
        if self.frac > frac {
            return Greater;
        }
        Equal
    }

    fn cmp(&self, o: &Loc) -> std::cmp::Ordering {
        self.cmp_values(o.seg, o.frac)
    }

    /// `getCoordinate(line)`.
    fn coordinate(&self, line: &[[f64; 2]]) -> [f64; 2] {
        let p0 = line[self.seg];
        if self.seg + 1 >= line.len() {
            return p0;
        }
        let p1 = line[self.seg + 1];
        if self.frac <= 0.0 {
            return p0;
        }
        if self.frac >= 1.0 {
            return p1;
        }
        [
            (p1[0] - p0[0]) * self.frac + p0[0],
            (p1[1] - p0[1]) * self.frac + p0[1],
        ]
    }
}

/// `Distance.pointToSegment(p, a, b)`.
fn point_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let dist = |u: [f64; 2], v: [f64; 2]| {
        let (dx, dy) = (u[0] - v[0], u[1] - v[1]);
        (dx * dx + dy * dy).sqrt()
    };
    if a[0] == b[0] && a[1] == b[1] {
        return dist(p, a);
    }
    let len2 = (b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1]);
    let r = ((p[0] - a[0]) * (b[0] - a[0]) + (p[1] - a[1]) * (b[1] - a[1])) / len2;
    if r <= 0.0 {
        return dist(p, a);
    }
    if r >= 1.0 {
        return dist(p, b);
    }
    let s = ((a[1] - p[1]) * (b[0] - a[0]) - (a[0] - p[0]) * (b[1] - a[1])) / len2;
    s.abs() * len2.sqrt()
}

/// `LineSegment.segmentFraction(p)`.
fn segment_fraction(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let f = if p == a {
        0.0
    } else if p == b {
        1.0
    } else {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx * dx + dy * dy;
        if len <= 0.0 {
            f64::NAN
        } else {
            ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len
        }
    };
    if f < 0.0 {
        0.0
    } else if f > 1.0 || f.is_nan() {
        1.0
    } else {
        f
    }
}

mod projection;

/// `ExtractLineByLocation.computeLinear(start, end)`; `None` when JTS would
/// not give a single line.
fn compute_linear(line: &[[f64; 2]], start: Loc, end: Loc, pts: &mut Line) -> Option<()> {
    pts.clear();
    if !start.is_vertex() {
        pts.push(start.coordinate(line));
    }
    let mut vi = if start.frac > 0.0 {
        start.seg + 1
    } else {
        start.seg
    };
    let mut ended = false;
    while vi < line.len() {
        if end.cmp_values(vi, 0.0) == std::cmp::Ordering::Less {
            break;
        }
        pts.push(line[vi]);
        if vi + 1 >= line.len() {
            ended = true; // endLine(): a point after it would start a second line
        }
        vi += 1;
    }
    if !end.is_vertex() {
        if ended {
            return None;
        }
        pts.push(end.coordinate(line));
    }
    match pts.len() {
        0 => None,
        1 => {
            pts.push(pts[0]);
            Some(())
        }
        _ => Some(()),
    }
}

/// `ExtractLineByLocation.extract(line, start, end)`.
fn extract(line: &[[f64; 2]], start: Loc, end: Loc, pts: &mut Line) -> Option<()> {
    if end.cmp(&start) == std::cmp::Ordering::Less {
        compute_linear(line, end, start, pts)?;
        pts.reverse();
        Some(())
    } else {
        compute_linear(line, start, end, pts)
    }
}

/// R5's projected stop locations along a pattern's shape: `(segment,
/// fraction as float)` per stop of the pattern.
fn stop_locations(
    layer: &TransitLayer,
    pattern: usize,
    shape: &[[f64; 2]],
) -> Option<Vec<(u32, f32)>> {
    let first = shape.first()?;
    let x_scale = first[1].to_radians().cos().abs();
    let projected: Line = shape.iter().map(|p| [p[0] / x_scale, p[1]]).collect();
    let mut index = projection::Projector::new(&projected, layer.patterns[pattern].stops.len());
    layer.patterns[pattern]
        .stops
        .iter()
        .map(|&s| {
            let s = s as usize;
            let pt = [layer.stop_lon[s] / x_scale, layer.stop_lat[s]];
            let l = index.locate(pt)?;
            Some((u32::try_from(l.seg).ok()?, l.frac as f32))
        })
        .collect()
}

/// The hops of a pattern with a GTFS shape: the shape cut at each pair of
/// consecutive stops. `Err` with a reason when R5 would fail on this
/// pattern.
fn visit_hops(
    layer: &TransitLayer,
    pattern: usize,
    s: u32,
    mut emit: impl FnMut(usize, &mut Line),
) -> Result<(), &'static str> {
    let shape = &layer.shapes[s as usize];
    let projected;
    let locs = match layer
        .pattern_shape_cuts
        .get(pattern)
        .and_then(Option::as_deref)
    {
        Some(cuts) => cuts,
        None if shape.len() < 2 => return Err("a GTFS shape with fewer than two points"),
        None => {
            projected = stop_locations(layer, pattern, shape)
                .ok_or("a GTFS shape that cannot be projected")?;
            &projected
        }
    };
    // R5 cuts every hop of the pattern, and fails if any one fails
    if locs.len() != layer.patterns[pattern].stops.len() {
        return Err("a GTFS shape with a different number of cuts and stops");
    }
    // Consumers that only need distances or part of the route can
    // reuse the same storage. A scenario can take ownership of a hop.
    let mut hop = Line::new();
    for (i, w) in locs.windows(2).enumerate() {
        let a = Loc::new(i64::from(w[0].0), f64::from(w[0].1));
        let b = Loc::new(i64::from(w[1].0), f64::from(w[1].1));
        extract(shape, a, b, &mut hop).ok_or("a GTFS shape that cannot be cut at its stops")?;
        emit(i, &mut hop);
    }
    Ok(())
}

/// The hops of a pattern along its shape, one line per pair of
/// consecutive stops: `None` for a pattern without a shape, `Some(None)`
/// when its shape cannot be cut at its stops.
pub(crate) fn pattern_hops(layer: &TransitLayer, pattern: usize) -> Option<Option<Vec<Line>>> {
    let s = layer.pattern_shape.get(pattern).copied().flatten()?;
    let mut hops = Vec::new();
    Some(
        visit_hops(layer, pattern, s, |_, hop| hops.push(std::mem::take(hop)))
            .ok()
            .map(|()| hops),
    )
}

/// The line of a ride from stop position `from` to `to` of a pattern:
/// its hops' points one after the other (the shared stop repeated, as
/// `TripLeg.augmentTransitLeg` adds them). `Err` with a reason when R5
/// would fail on this pattern.
pub(crate) fn ride_line(
    net: &StreetNetwork,
    layer: &TransitLayer,
    pattern: usize,
    from: usize,
    to: usize,
) -> Result<Line, &'static str> {
    let pat = &layer.patterns[pattern];
    let mut out: Line = Vec::new();
    match layer.pattern_shape.get(pattern).copied().flatten() {
        Some(s) => {
            if from > to || to >= pat.stops.len() {
                return Err("ride positions outside the pattern");
            }
            visit_hops(layer, pattern, s, |i, hop| {
                if (from..to).contains(&i) {
                    out.extend_from_slice(hop);
                }
            })?;
        }
        None => {
            let point = |stop: u32| {
                let v = layer.stop_vertex[stop as usize].max(0) as usize;
                [f64::from(net.v_lon[v]) / 1e7, f64::from(net.v_lat[v]) / 1e7]
            };
            for i in from..to {
                out.push(point(pat.stops[i]));
                out.push(point(pat.stops[i + 1]));
            }
        }
    }
    Ok(out)
}

/// Metres along the lines [`ride_line`] draws from the first stop of a
/// pattern to each of its stops (0 for the first): the lengths of the hops
/// added up, each measured as the legs of itineraries measure their lines
/// (haversine, not rounded). `None` when the lines cannot be drawn (the
/// shape cannot be cut at the stops) or would not say where the vehicle
/// goes (a pattern without a shape with a stop that is not linked to the
/// streets, whose position the lines do not have).
pub(crate) fn stop_distances(
    net: &StreetNetwork,
    layer: &TransitLayer,
    pattern: usize,
    meter: &mut crate::fastmath_trig::Length,
) -> Option<Vec<f64>> {
    let pat = &layer.patterns[pattern];
    let mut out = Vec::with_capacity(pat.stops.len());
    let mut acc = 0.0f64;
    out.push(acc);
    match layer.pattern_shape.get(pattern).copied().flatten() {
        Some(s) => {
            visit_hops(layer, pattern, s, |_, hop| {
                acc += meter.metres(hop);
                out.push(acc);
            })
            .ok()?;
        }
        None => {
            let point = |stop: u32| {
                let v = usize::try_from(layer.stop_vertex[stop as usize]).ok()?;
                Some([f64::from(net.v_lon[v]) / 1e7, f64::from(net.v_lat[v]) / 1e7])
            };
            for w in pat.stops.windows(2) {
                acc += meter.metres(&[point(w[0])?, point(w[1])?]);
                out.push(acc);
            }
        }
    }
    (out.len() == pat.stops.len().max(1)).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_scratch_does_not_leak_vertices_between_forward_reverse_and_point_hops() {
        let line = [[0., 0.], [8., 8.], [10., 6.], [12., 8.]];
        let mut scratch = vec![[1., 1.]; 17];
        let a = Loc::new(0, 0.5);
        let b = Loc::new(2, 0.5);
        let c = Loc::new(0, 1.0);
        extract(&line, a, b, &mut scratch).unwrap();
        assert_eq!(scratch, [[4., 4.], [8., 8.], [10., 6.], [11., 7.]]);
        let ptr = scratch.as_ptr();
        extract(&line, b, a, &mut scratch).unwrap();
        assert_eq!(scratch, [[11., 7.], [10., 6.], [8., 8.], [4., 4.]]);
        extract(&line, c, c, &mut scratch).unwrap();
        assert_eq!(scratch, [[8., 8.], [8., 8.]]);
        assert_eq!(scratch.as_ptr(), ptr);
    }
}
