//! Link an access walk to the same street projection used for routing.
//! A connector has no evidence of a walkable path and stays separate.
use crate::model::{Coordinate, EndpointConnector, Journey, Leg, StreetLeg};
use viafold_kernel::{Mode, Network, find_snap};
// Adapted from VIGO 1.1.0 geo.rs, Copyright 2026 VIGO contributors.
// Apache-2.0. Keep distances in meters and constrain rounding near antipodes.
const EARTH_RADIUS_M: f64 = 6_371_008.8;
fn haversine_m(a: [f64; 2], b: [f64; 2]) -> f64 {
    let value = ((b[1] - a[1]).to_radians() / 2.0).sin().powi(2)
        + a[1].to_radians().cos()
            * b[1].to_radians().cos()
            * ((b[0] - a[0]).to_radians() / 2.0).sin().powi(2);
    EARTH_RADIUS_M
        * 2.0
        * value
            .clamp(0.0, 1.0)
            .sqrt()
            .atan2((1.0 - value).max(0.0).sqrt())
}

fn xy(p: Coordinate) -> [f64; 2] {
    [p.longitude(), p.latitude()]
}

fn distance(a: Coordinate, b: Coordinate) -> f64 {
    haversine_m(xy(a), xy(b))
}

// Test an actual street snap against a local polyline segment. Restrict
// projection to one segment. Do not extend an edge or bridge a gap.
fn on_segment(s: Coordinate, a: Coordinate, b: Coordinate) -> bool {
    let scale = s.latitude().to_radians().cos();
    let dx = (b.longitude() - a.longitude()) * scale;
    let dy = b.latitude() - a.latitude();
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 || (b.longitude() - a.longitude()).abs() > 180.0 {
        return false;
    }
    let t = (((s.longitude() - a.longitude()) * scale * dx + (s.latitude() - a.latitude()) * dy)
        / len2)
        .clamp(0.0, 1.0);
    let p = Coordinate::new(
        a.longitude() + (b.longitude() - a.longitude()) * t,
        a.latitude() + dy * t,
    );
    // Fixed-point graph coordinates are quantized at 1e-7 degrees.
    distance(s, p) <= 0.1
}

fn trim_access(line: &mut Vec<Coordinate>, snap: Coordinate) -> bool {
    let Some(i) = line.windows(2).position(|w| on_segment(snap, w[0], w[1])) else {
        return false;
    };
    line.drain(..i);
    line[0] = snap;
    if distance(line[1], snap) < 0.1 {
        line.remove(1);
    }
    line.len() >= 2
}

fn align_access(net: &Network, walk: &mut StreetLeg, origin: Coordinate) -> Result<bool, String> {
    let Some(shape) = walk.geometry.as_mut() else {
        return Ok(false);
    };
    // Peabiru's street_path_line includes the full first edge, even if
    // the trip started partway along it. Repeat its 300 m / 1600 m snap.
    let point = (origin.latitude(), origin.longitude());
    let Some(s) = find_snap(net, &[point], 1600.0, Mode::Walk).map_err(|e| e.to_string())?[0]
    else {
        return Ok(false);
    };
    let snap = Coordinate::new(s.lon, s.lat);
    if !trim_access(&mut shape.coordinates, snap) {
        return Ok(false);
    }
    let gap = distance(origin, snap);
    if gap > 0.1 {
        walk.endpoint_connector = Some(EndpointConnector {
            source: "coordinate-snap".into(),
            street_path_verified: false,
            coordinates: Some([origin, snap]),
            distance_km: gap / 1000.,
        });
    }
    // Length of the original unclipped line would now be misleading.
    walk.distance_meters = None;
    Ok(true)
}

pub(crate) fn check_endpoints(
    net: &Network,
    journey: &mut Journey,
    origin: Coordinate,
    destination: Coordinate,
) -> Result<Vec<usize>, String> {
    let mut omitted = Vec::new();
    let count = journey.legs.len();
    for (index, leg) in journey.legs.iter_mut().enumerate() {
        let Leg::Walk(walk) = leg else { continue };
        let mut valid = walk.geometry.is_some();
        if index == 0 {
            if walk
                .from
                .coordinate
                .is_none_or(|p| distance(origin, p) > 0.1)
            {
                valid = align_access(net, walk, origin)?;
            }
            walk.from.coordinate = Some(origin);
        }
        if index + 1 == count {
            valid &= walk
                .to
                .coordinate
                .is_some_and(|p| distance(destination, p) <= 0.1);
            walk.to.coordinate = Some(destination);
        }
        if !valid {
            walk.geometry = None;
            walk.distance_meters = None;
            walk.endpoint_connector = None;
            omitted.push(index);
        }
    }
    Ok(omitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_the_access_edge_only_at_the_street_snap() {
        let p = |x| Coordinate::new(x, 10.0);
        let mut line = vec![p(0.), p(0.001), p(0.002), p(0.003)];
        assert!(!trim_access(&mut line, p(-0.002)));
        assert!(trim_access(&mut line, p(0.0015)));
        assert_eq!(line, [p(0.0015), p(0.002), p(0.003)]);
        assert!(!trim_access(&mut line, p(0.003)));
    }
}
