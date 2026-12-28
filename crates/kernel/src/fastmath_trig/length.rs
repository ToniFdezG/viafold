//! Exact haversine lengths for polylines. Consecutive edges share a
//! converted endpoint and often repeat the same angular differences.
use super::{asin, cos, pow, sin, to_radians};

// The largest table is worthwhile only in a study with many edges.
// Neither the table nor its index survives the caller's traversal.
const SMALL: usize = 1 << 10;
const MEDIUM: usize = 1 << 14;
const LARGE: usize = 1 << 16;
type Entry = (u64, f64);

#[derive(Default)]
pub(crate) struct Length {
    edges: usize,
    entries: Box<[Entry]>,
}

impl Length {
    pub(crate) fn metres(&mut self, line: &[[f64; 2]]) -> f64 {
        if line.len() < 2 {
            return 0.;
        }
        self.edges = self.edges.saturating_add(line.len() - 1);
        if self.edges < 16 {
            return line
                .windows(2)
                .map(|w| super::haversine_m(w[0][1], w[0][0], w[1][1], w[1][0]))
                .sum();
        }
        let slots = match self.edges {
            0..8192 => SMALL,
            8192..524_288 => MEDIUM,
            _ => LARGE,
        };
        if self.entries.len() != slots {
            // Evict the previous tier before growth. An all-zero entry
            // already answers the zero-angle query exactly.
            self.entries = Box::default();
            self.entries = vec![(0, 0.); slots].into_boxed_slice();
        }
        let entries = &mut self.entries;
        let shift = 64 - slots.ilog2();
        let convert = |p: [f64; 2]| {
            let lat = to_radians(p[1]);
            (lat, to_radians(p[0]), cos(lat))
        };
        let mut a = convert(line[0]);
        let mut sum = 0.;
        for &p in &line[1..] {
            let b = convert(p);
            let lat = sine_square(entries, shift, (b.0 - a.0) / 2.);
            let lon = sine_square(entries, shift, (b.1 - a.1) / 2.);
            let under = lat + a.2 * b.2 * lon;
            sum += super::R5_DIAMETER_M * asin(under.sqrt());
            a = b;
        }
        sum
    }
}

fn sine_square(table: &mut [Entry], shift: u32, angle: f64) -> f64 {
    // This sine differs only in sign for opposite angles. The exponent
    // is exactly two. Retain the original power operation and its rounding.
    let bits = angle.abs().to_bits();
    let index = bits.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> shift;
    let slot = &mut table[index as usize];
    if slot.0 != bits {
        *slot = (bits, pow(sin(angle), 2.));
    }
    slot.1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_scratch_grows_only_after_enough_edges() {
        let mut meter = Length::default();
        for (total, size) in [
            (15, 0),
            (16, SMALL),
            (8191, SMALL),
            (8192, MEDIUM),
            (524_287, MEDIUM),
            (524_288, LARGE),
            (usize::MAX, LARGE),
        ] {
            meter.edges = total - 1;
            let a = [0.0, -0.0];
            let b = [0.125, -0.25];
            let expected = super::super::haversine_m(a[1], a[0], b[1], b[0]);
            assert_eq!(meter.metres(&[a, b]).to_bits(), expected.to_bits());
            assert_eq!(meter.entries.len(), size);
        }
        assert_eq!(meter.metres(&[[0., 0.], [0., 0.]]), 0.);
        assert_eq!(meter.edges, usize::MAX);
    }

    #[test]
    fn exact_against_independent_edges_before_and_after_collisions() {
        let mut meter = Length::default();
        for n in [0, 1, 2, 15, 16, 17, 4097, 2031, 3] {
            let mut line = Vec::new();
            for i in 0..n {
                let v = f64::from(i);
                let (x, y) = (v * 0.015, v * 0.001);
                line.push(match i % 9 {
                    0 => [-0., 0.],
                    1 => [0., -0.],
                    2 => [179.99999, 89.9999],
                    3 => [-179.99999, 89.9999],
                    4 => [x, y],
                    5 => [x + 0.001, y - 0.002],
                    6 => line[i as usize - 1],
                    _ => [-x, -y],
                });
            }
            for _ in 0..2 {
                let expected: f64 = line
                    .windows(2)
                    .map(|w| super::super::haversine_m(w[0][1], w[0][0], w[1][1], w[1][0]))
                    .sum();
                assert_eq!(meter.metres(&line), expected);
                if n > 1 {
                    assert_eq!(meter.metres(&line).to_bits(), expected.to_bits());
                }
                line.reverse();
            }
        }
    }
}
