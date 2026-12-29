//! Lossless coordinates with a shared prefix for nearby points.

use crate::saved::{columns::Columns, io::Read};

type Point = (i32, i32);

/// Consecutive points often share the high words of both coordinates.
/// The first point in each block starts a run. Bit i marks each following
/// change within that block. Ranges can start in the middle of a run.
#[derive(Clone, Debug)]
pub(crate) enum Points {
    Plain(Vec<Point>),
    Packed {
        blocks: Vec<(u32, u32)>,
        high: Vec<(i16, i16)>,
        low: Vec<i32>,
    },
}

impl Default for Points {
    fn default() -> Self {
        Self::Plain(Vec::new())
    }
}

struct Encoder {
    blocks: Vec<(u32, u32)>,
    high: Vec<(i16, i16)>,
    last: (i16, i16),
    len: usize,
}

impl Encoder {
    fn new(n: usize) -> Self {
        let count = n.div_ceil(32);
        Self {
            blocks: Vec::with_capacity(count),
            high: Vec::with_capacity(count),
            last: (0, 0),
            len: 0,
        }
    }

    /// The caller retains the low words in the space of one latitude.
    #[inline]
    fn push(&mut self, y: i32, x: i32) -> i32 {
        let pos = self.len % 32;
        self.len += 1;
        let next = ((y >> 16) as i16, (x >> 16) as i16);
        if pos == 0 || next != self.last {
            if pos == 0 {
                self.blocks.push((self.high.len() as u32, 0));
            } else {
                self.blocks.last_mut().expect("started block").1 |= 1 << pos;
            }
            self.high.push(next);
            self.last = next;
        }
        (y << 16) | (x & 0xffff)
    }

    fn finish(mut self, low: Vec<i32>) -> Points {
        // A directory entry costs two high pairs. Use the plain form if
        // the directory would consume all the savings.
        let plain = self.len - self.high.len() <= 2 * self.blocks.len();
        self.high.shrink_to_fit();
        let mut points = Points::Packed {
            blocks: self.blocks,
            high: self.high,
            low,
        };
        if plain {
            points.edit();
        }
        points
    }
}

impl Points {
    /// Accumulate the range of each axis during decoding. Every subtraction
    /// between vertices or intermediate points must fit in an i32.
    pub(in crate::street) fn read(from: &mut Columns, lat: &[i32], lon: &[i32]) -> Read<Self> {
        fn bounds(values: &[i32]) -> (i32, i32) {
            values
                .iter()
                .fold((i32::MAX, i32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)))
        }
        let mut y_span = bounds(lat);
        let mut x_span = bounds(lon);
        let mut observe = |y: i32, x: i32| {
            y_span = (y_span.0.min(y), y_span.1.max(y));
            x_span = (x_span.0.min(x), x_span.1.max(x));
        };
        let mut ys: Vec<i32> = from.vec()?;
        let what = "edge geometry points";
        let points = if ys.len() > u32::MAX as usize {
            // An unreferenced tail can outgrow the prefix index.
            let mut plain = Vec::with_capacity(ys.len());
            from.zip(&mut ys, what, |&mut y, x| {
                observe(y, x);
                plain.push((y, x));
            })?;
            Self::Plain(plain)
        } else {
            let mut encoder = Encoder::new(ys.len());
            from.zip(&mut ys, what, |y, x| {
                observe(*y, x);
                *y = encoder.push(*y, x);
            })?;
            encoder.finish(ys)
        };
        for ((lo, hi), what) in [(y_span, "latitudes"), (x_span, "longitudes")] {
            if i64::from(hi) - i64::from(lo) > i64::from(i32::MAX) {
                return Err(format!("streets: {what} more than 2^31 units apart"));
            }
        }
        Ok(points)
    }

    pub(crate) fn compact(&mut self) {
        let Self::Plain(points) = self else { return };
        if points.is_empty() || points.len() > u32::MAX as usize {
            return;
        }
        let mut encoder = Encoder::new(points.len());
        let low = points.iter().map(|&(y, x)| encoder.push(y, x)).collect();
        *self = encoder.finish(low);
    }

    pub(in crate::street) fn len(&self) -> usize {
        match self {
            Self::Plain(points) => points.len(),
            Self::Packed { low, .. } => low.len(),
        }
    }

    pub(in crate::street) fn range(
        &self,
        start: usize,
        end: usize,
    ) -> impl Iterator<Item = Point> + '_ {
        (start..end).map(|i| match self {
            Self::Plain(points) => points[i],
            Self::Packed { blocks, high, low } => {
                let (first, changes) = blocks[i / 32];
                // Count changes at or before this point, including bit 31.
                let rank = (changes << (31 - (i % 32))).count_ones();
                let (a, b) = high[(first + rank) as usize];
                let y = (low[i] as u32 >> 16) as u16;
                let x = low[i] as u16;
                (
                    (i32::from(a) << 16) | i32::from(y),
                    (i32::from(b) << 16) | i32::from(x),
                )
            }
        })
    }

    pub(in crate::street) fn iter(&self) -> impl Iterator<Item = Point> + '_ {
        self.range(0, self.len())
    }

    pub(crate) fn edit(&mut self) -> &mut Vec<Point> {
        if let Self::Packed { .. } = self {
            *self = Self::Plain(self.iter().collect());
        }
        let Self::Plain(values) = self else {
            unreachable!()
        };
        values
    }
}
