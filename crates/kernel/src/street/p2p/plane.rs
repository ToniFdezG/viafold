//! A lower bound for walking and cycling, including station shortcuts.
//!
//! Use a separate plane for the search estimate. It is allowed to lose
//! distance. It must never measure a traversable edge longer than its
//! length or assign any distance to a timed station path.

use super::{Mode, Router, Split, StreetNetwork, ALLOWS_BIKE, ALLOWS_PEDESTRIAN, PATHWAY};

/// Each axis has at most 2^16 equal cells, plus a sentinel. The same
/// buffer first counts overlapping cuts, then stores retained lengths.
#[derive(Debug)]
struct Axis {
    min: i32,
    shift: u32,
    offsets: Vec<u32>,
}

impl Axis {
    fn new(coords: &[i32]) -> Option<Self> {
        let min = *coords.iter().min()?;
        let span = coords.iter().max()?.checked_sub(min)? as u32;
        // Grow with the graph up to a combined 512 KiB plus two sentinels.
        let bits = coords.len().min(1 << 16).next_power_of_two().ilog2();
        let shift = (u32::BITS - span.leading_zeros()).saturating_sub(bits);
        Some(Self {
            min,
            shift,
            offsets: vec![0; (span >> shift) as usize + 2],
        })
    }

    /// Collapse each cell touched by [a,b). The difference array counts
    /// starts minus ends modulo 2^32. There are at most i32::MAX pairs.
    fn cut(&mut self, a: i32, b: i32) {
        if a == b {
            return;
        }
        let first = ((a.min(b) - self.min) as u32 >> self.shift) as usize;
        let end = (((a.max(b) - self.min - 1) as u32 >> self.shift) + 1) as usize;
        self.offsets[first] = self.offsets[first].wrapping_add(1);
        self.offsets[end] = self.offsets[end].wrapping_sub(1);
    }

    fn finish(&mut self) {
        let mut active = 0u32;
        let mut retained = 0u32;
        // The last entry is a sentinel. Its own width is never read.
        let width = 1u32 << self.shift;
        for offset in &mut self.offsets {
            active = active.wrapping_add(*offset);
            *offset = retained;
            if active == 0 {
                retained = retained.saturating_add(width);
            }
        }
        debug_assert_eq!(active, 0);
    }

    /// Across a collapsed cell the output is constant. Across every
    /// other cell it advances by exactly the input displacement.
    fn map(&self, x: i32) -> u32 {
        let delta = (x - self.min) as u32;
        let i = (delta >> self.shift) as usize;
        let within = delta & ((1 << self.shift) - 1);
        (self.offsets[i] + within).min(self.offsets[i + 1])
    }
}

/// Stored once per street graph. No query speeds or service policy.
#[derive(Debug)]
pub(crate) struct Plane {
    lat: Axis,
    lon: Axis,
    lon_mm: f64,
}

const LAT_MM: f64 = 11.0;

impl Plane {
    fn build(net: &StreetNetwork) -> Option<Self> {
        let mut lat = Axis::new(&net.v_lat)?;
        let mut lon = Axis::new(&net.v_lon)?;
        let max_lat = net.v_lat.iter().map(|x| x.unsigned_abs()).max()?;
        // This only chooses an initial scale. Check every edge below.
        let lon_mm = LAT_MM * (f64::from(max_lat) / 1e7).min(90.).to_radians().cos();
        for (i, (&a, &b)) in net.pair_from.iter().zip(&net.pair_to).enumerate() {
            let flags = net.edge_flags[2 * i] | net.edge_flags[2 * i + 1];
            if flags & (ALLOWS_BIKE | ALLOWS_PEDESTRIAN) == 0 {
                continue;
            }
            let (a, b) = (a as usize, b as usize);
            let (x0, x1) = (net.v_lon[a], net.v_lon[b]);
            let (y0, y1) = (net.v_lat[a], net.v_lat[b]);
            let x = f64::from(x0 - x1) * lon_mm;
            let y = f64::from(y0 - y1) * LAT_MM;
            let len = f64::from(net.pair_length_mm[i]);
            if flags & PATHWAY != 0 || x * x + y * y > len * len {
                lat.cut(y0, y1);
                lon.cut(x0, x1);
            }
        }
        lat.finish();
        lon.finish();
        Some(Self { lat, lon, lon_mm })
    }

    fn position(&self, net: &StreetNetwork, v: u32) -> [f64; 2] {
        let i = v as usize;
        [
            f64::from(self.lat.map(net.v_lat[i])) * LAT_MM,
            f64::from(self.lon.map(net.v_lon[i])) * self.lon_mm,
        ]
    }
}

pub(super) struct Bound<'a> {
    plane: &'a Plane,
    ends: [[f64; 2]; 2],
    seconds_per_mm: f64,
}

impl<'a> Bound<'a> {
    pub(super) fn new(r: &Router<'a>, d: Split) -> Option<Self> {
        // Slopes may speed up either mode. Use elapsed time alone until
        // a bound for their per-edge rounding has been established.
        if !r.net.edge_slope.is_empty() || r.req.stairs_time_factor < 1. {
            return None;
        }
        let speed = match r.mode {
            Mode::Walk => r.req.walk,
            Mode::Bicycle => r.req.bike.max(r.req.walk),
            Mode::Car => return None,
        };
        let plane = r
            .net
            .plane
            .get_or_init(|| Plane::build(r.net).map(std::sync::Arc::new))
            .as_deref()?;
        Some(Self {
            plane,
            ends: [d.vertex0, d.vertex1].map(|v| plane.position(r.net, v)),
            seconds_per_mm: 0.001 / f64::from(speed),
        })
    }

    /// Every completion visits at least one endpoint before paying
    /// a nonnegative partial-edge cost. Apply the triangle inequality
    /// on the contracted plane. Round down and allow one millimetre
    /// for floating-point arithmetic, even at the largest coordinates.
    #[inline]
    pub(super) fn seconds(&self, net: &StreetNetwork, vertex: u32) -> i32 {
        let [y, x] = self.plane.position(net, vertex);
        let [a, b] = self
            .ends
            .map(|[v, u]| (y - v) * (y - v) + (x - u) * (x - u));
        ((a.min(b).sqrt() - 1.).max(0.) * self.seconds_per_mm) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::Axis;

    #[test]
    fn contractions_cover_overlaps_in_both_directions_without_discontinuities() {
        let coords: Vec<_> = (0..650).map(|i| i * 151 - 52_000).collect();
        let mut axis = Axis::new(&coords).unwrap();
        let cuts = [
            (-47_001, -43_215),
            (-43_000, -43_218),
            (14_222, 14_221),
            (0, 0),
        ];
        for (a, b) in cuts {
            axis.cut(a, b);
        }
        axis.finish();
        for (a, b) in cuts {
            assert_eq!(axis.map(a), axis.map(b));
        }
        let mut previous = 0;
        for x in coords[0]..=*coords.last().unwrap() {
            let value = axis.map(x);
            assert!(value == previous || value == previous + 1);
            previous = value;
        }
        assert!(previous > 90_000);
    }

    #[test]
    fn wide_or_degenerate_axes_obey_the_storage_bound() {
        assert!(Axis::new(&[i32::MIN, i32::MAX]).is_none());
        assert!(Axis::new(&[]).is_none());
        for mut coords in [vec![i32::MIN, -1], vec![13, 13], vec![0, i32::MAX]] {
            for n in [2, 3, 200_000] {
                coords.resize(n, coords[0]);
                let mut axis = Axis::new(&coords).unwrap();
                axis.finish();
                assert!(axis.offsets.len() <= (1 << 16) + 1);
                assert_eq!(axis.map(coords[1]), coords[0].abs_diff(coords[1]));
                let mut cut = Axis::new(&coords).unwrap();
                cut.cut(coords[1], coords[0]);
                cut.finish();
                assert_eq!(cut.map(coords[0]), cut.map(coords[1]));
            }
        }
    }
}
