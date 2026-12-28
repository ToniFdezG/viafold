//! Find the closest segment in source order. The index lives only while
//! projecting one pattern. A stop may return to any earlier part of a loop.
use super::{point_to_segment, segment_fraction, Loc};

type Point = [f64; 2];
// Up to 256 KiB for one projection. Very small displacements and
// extreme coordinates fall back to the original exhaustive calculation.
const MAX_BOXES: usize = 8192;
const COORDINATE_LIMIT: f64 = 1e8;
// A deliberately wide guard for the dot/cross products, division and
// square root in point_to_segment. It affects eligibility for pruning
// only. No guard is added to a measured distance or a tie comparison.
const GUARD: f64 = 512. * f64::EPSILON * COORDINATE_LIMIT;
const MIN_WIDTH: usize = 16;

struct Envelope {
    lo: Point,
    hi: Point,
}

impl Envelope {
    fn new(line: &[Point]) -> Option<Self> {
        let mut lo = line[0];
        let mut hi = lo;
        for &p in line {
            if !ordinary(p) {
                return None;
            }
            for axis in 0..2 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
        // Keep the exhaustive path for underflow-prone nonzero lengths.
        if line.windows(2).any(|s| {
            s[0] != s[1] && (s[1][0] - s[0][0]).abs().max((s[1][1] - s[0][1]).abs()) < 1e-80
        }) {
            return None;
        }
        Some(Self { lo, hi })
    }

    fn outside(&self, p: Point, pad: f64) -> bool {
        self.lo[0] - p[0] > pad
            || p[0] - self.hi[0] > pad
            || self.lo[1] - p[1] > pad
            || p[1] - self.hi[1] > pad
    }
}

fn ordinary(p: Point) -> bool {
    p[0].abs() <= COORDINATE_LIMIT && p[1].abs() <= COORDINATE_LIMIT
}

pub(super) struct Projector<'a> {
    line: &'a [Point],
    boxes: Vec<Envelope>,
    width: usize,
    previous: usize,
}

impl<'a> Projector<'a> {
    pub(super) fn new(line: &'a [Point], stops: usize) -> Self {
        let edges = line.len().saturating_sub(1);
        let width = edges.div_ceil(MAX_BOXES).max(MIN_WIDTH);
        let boxes = if edges >= 3 * width && stops > 1 {
            (0..edges)
                .step_by(width)
                .map(|start| Envelope::new(&line[start..=(start + width).min(edges)]))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            line,
            boxes,
            width,
            previous: 0,
        }
    }

    pub(super) fn locate(&mut self, p: Point) -> Option<Loc> {
        let line = self.line;
        let edges = line.len().checked_sub(1)?;
        if edges == 0 {
            return None;
        }
        let mut distance = f64::MAX;
        let mut winner = None;
        let mut scan = |start: usize, end: usize| {
            for i in start..end {
                let d = point_to_segment(p, line[i], line[i + 1]);
                if d < distance {
                    distance = d;
                    winner = Some(i);
                    if d == 0. {
                        break;
                    }
                }
            }
            distance
        };
        if self.boxes.is_empty() || !ordinary(p) {
            scan(0, edges);
        } else {
            // The previous segment supplies only an upper bound. Keep
            // original order for ties. Axis separation lower-bounds the
            // true segment distance. Leave twice the current distance
            // plus a roundoff guard for the projection arithmetic.
            let i = self.previous;
            let mut upper = point_to_segment(p, line[i], line[i + 1]);
            for (j, envelope) in self.boxes.iter().enumerate() {
                if envelope.outside(p, 2. * upper + GUARD) {
                    continue;
                }
                let start = j * self.width;
                let best = scan(start, (start + self.width).min(edges));
                if best == 0. {
                    break;
                }
                upper = upper.min(best);
            }
        }
        let i = winner?;
        self.previous = i;
        Some(Loc::new(
            i as i64,
            segment_fraction(p, line[i], line[i + 1]),
        ))
    }
}

#[cfg(test)]
mod tests;
