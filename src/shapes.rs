//! Link an access walk to the same street projection used for routing.
//! A connector has no evidence of a walkable path and stays separate.
use crate::Projection;
use crate::model::{Coordinate, EndpointConnector, Journey, Leg, StreetLeg};
// Modified for Viafold from geo.rs. Original attribution in licenses/journeys/NOTICE.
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

pub(crate) fn distance(a: Coordinate, b: Coordinate) -> f64 {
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

fn clip(leg: &mut StreetLeg, snap: Coordinate, reverse: bool) -> bool {
    let Some(shape) = &mut leg.geometry else {
        return false;
    };
    if reverse {
        shape.coordinates.reverse();
    }
    let ok = if shape
        .coordinates
        .first()
        .is_some_and(|&p| distance(p, snap) <= 0.1)
    {
        true
    } else {
        leg.distance_meters = None;
        trim_access(&mut shape.coordinates, snap)
    };
    if reverse {
        shape.coordinates.reverse();
    }
    ok
}

/// Only trim at the actual street projections. Keep off-street connectors
/// out of the street geometry. Both gaps remain in the candidate even if
/// an unusable shape must be suppressed.
pub(crate) fn check_endpoints(
    journey: &mut Journey,
    origin: Coordinate,
    destination: Coordinate,
    snaps: [Projection; 2],
) -> Vec<usize> {
    let mut omitted = Vec::new();
    let count = journey.legs.len();
    for (index, leg) in journey.legs.iter_mut().enumerate() {
        let is_walk = matches!(leg, Leg::Walk(_));
        let (Leg::Walk(walk) | Leg::Bike(walk) | Leg::Drive(walk)) = leg else {
            continue;
        };
        if count == 1
            && origin == destination
            && walk.duration_seconds == Some(0)
            && walk.distance_meters == Some(0)
            && walk.geometry.is_none()
        {
            // No connector or street was traversed. A missing shape is
            // intentional here, so there is no geometry omission to flag.
            walk.from.coordinate = Some(origin);
            walk.to.coordinate = Some(destination);
            continue;
        }
        let mut valid = walk.geometry.is_some();
        if index == 0 {
            if !snaps[0].at_entrance {
                valid &= clip(walk, snaps[0].street, false);
            }
            if !snaps[0].at_entrance && snaps[0].gap_m > 0.1 {
                walk.endpoint_connector = Some(EndpointConnector {
                    source: "coordinate-snap".into(),
                    street_path_verified: false,
                    coordinates: Some([origin, snaps[0].street]),
                    distance_km: snaps[0].gap_m / 1000.,
                });
            }
            walk.from.coordinate = Some(origin);
        }
        if index + 1 == count {
            if !snaps[1].at_entrance {
                valid &= clip(walk, snaps[1].street, true);
            }
            if !snaps[1].at_entrance && snaps[1].gap_m > 0.1 && walk.endpoint_connector.is_none() {
                walk.endpoint_connector = Some(EndpointConnector {
                    source: "coordinate-snap".into(),
                    street_path_verified: false,
                    coordinates: Some([snaps[1].street, destination]),
                    distance_km: snaps[1].gap_m / 1000.,
                });
            }
            walk.to.coordinate = Some(destination);
        }
        if !valid {
            walk.geometry = None;
            walk.distance_meters = None;
            walk.endpoint_connector = None;
            if is_walk {
                omitted.push(index);
            }
        }
    }
    omitted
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
