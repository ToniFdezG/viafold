//! Positions are WGS84 longitude first. The radius is an inclusive
//! great-circle distance. It never uses the street attachment.
use super::Near;
use crate::{Coordinate, location};

#[derive(Default)]
pub(super) struct Area {
    bbox: Option<[f64; 4]>,
    near: Option<Near>,
}

impl Area {
    pub(super) fn new(bbox: Option<[f64; 4]>, near: Option<Near>) -> Result<Self, String> {
        if let Some([west, south, east, north]) = bbox {
            location(&Coordinate::new(west, south))?;
            location(&Coordinate::new(east, north))?;
            if south > north {
                return Err("bbox south must be at or below north".into());
            }
        }
        if let Some(n) = near {
            location(&n.point)?;
            if !n.radius_m.is_finite() || n.radius_m < 0.0 {
                return Err("radius_m must be finite and nonnegative".into());
            }
        }
        Ok(Self { bbox, near })
    }

    /// The outer option denotes inclusion, the inner one a requested distance.
    pub(super) fn select(&self, point: Option<Coordinate>) -> Option<Option<f64>> {
        if let Some([west, south, east, north]) = self.bbox {
            let p = point?;
            let lon = p.longitude();
            let inside = |x| {
                if west <= east {
                    west <= x && x <= east
                } else {
                    x >= west || x <= east
                }
            };
            if !(south..=north).contains(&p.latitude())
                || !(inside(lon) || lon.abs() == 180.0 && inside(-lon))
            {
                return None;
            }
        }
        if let Some(n) = self.near {
            let d = distance(n.point, point?);
            return (d <= n.radius_m).then_some(Some(d));
        }
        Some(None)
    }
}

fn distance(center: Coordinate, other: Coordinate) -> f64 {
    let mut delta = other.longitude() - center.longitude();
    if center.latitude().abs() == 90.0 || other.latitude().abs() == 90.0 {
        delta = 0.0;
    } else if delta > 180.0 {
        delta -= 360.0
    } else if delta < -180.0 {
        delta += 360.0
    }
    crate::shapes::distance(
        Coordinate::new(0.0, center.latitude()),
        Coordinate::new(delta, other.latitude()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(x: f64, y: f64) -> Coordinate {
        Coordinate::new(x, y)
    }
    #[test]
    fn zero_radius_includes_the_same_meridian_and_pole() {
        for (center, p) in [
            (at(-180., 2.), at(180., 2.)),
            (at(45., 90.), at(-110., 90.)),
            (at(-1., -90.), at(177., -90.)),
        ] {
            let area = Area::new(
                None,
                Some(Near {
                    point: center,
                    radius_m: 0.,
                }),
            )
            .unwrap();
            assert_eq!(area.select(Some(p)), Some(Some(0.0)));
            assert_eq!(area.select(None), None);
            assert_eq!(area.select(Some(at(0., 0.))), None);
        }
    }
    #[test]
    fn wrapped_longitude_box_and_radius_share_inclusive_boundaries() {
        let center = at(179., 0.);
        let other = at(-179., 0.);
        let limit = distance(center, other);
        assert!((limit - 2.0_f64.to_radians() * 6_371_008.8).abs() < 1e-8);
        let area = |radius_m| {
            Area::new(
                Some([178., 0., -179., 1.]),
                Some(Near {
                    point: center,
                    radius_m,
                }),
            )
            .unwrap()
        };
        assert_eq!(area(limit).select(Some(other)), Some(Some(limit)));
        assert_eq!(area(limit.next_down()).select(Some(other)), None);
        assert_eq!(area(limit).select(Some(at(177.5, 0.))), None);
        assert_eq!(area(limit).select(Some(at(179., -0.1))), None);
        for edge in [-180., 180.] {
            let a = Area::new(Some([edge, -20., edge, 20.]), None).unwrap();
            assert_eq!(a.select(Some(at(-edge, 20.))), Some(None));
            assert_eq!(a.select(Some(at(0., 0.))), None);
        }
        assert!(
            (distance(at(0., 0.), at(180., 0.)) - std::f64::consts::PI * 6_371_008.8).abs() < 1e-8
        );
        assert_eq!(Area::default().select(None), Some(None));
    }
}
