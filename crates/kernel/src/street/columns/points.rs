//! Lossless coordinates with a shared prefix for nearby points.

use crate::saved::{columns::Columns, io::Read};

type Point = (i32, i32);

#[inline]
fn prefix((y, x): Point) -> (i16, i16) {
    ((y >> 16) as i16, (x >> 16) as i16)
}

/// A build already owns every point. Only allocate a second set of
/// columns after enough shared prefixes have paid for the directory.
fn worth_packing(points: &[Point]) -> bool {
    let mut needed = 2 * points.len().div_ceil(32) + 1;
    for block in points.chunks(32) {
        for pair in block.windows(2) {
            if prefix(pair[0]) == prefix(pair[1]) {
                needed -= 1;
                if needed == 0 {
                    return true;
                }
            }
        }
    }
    false
}

/// Consecutive points often share the high words of both coordinates.
/// The first point in each block starts a run. Bit i marks each following
/// change within that block. Ranges can start in the middle of a run.
#[derive(Clone, Debug)]
pub(crate) enum Points {
    Plain(Vec<Point>),
    /// No prefix savings. Keep the two columns allocated during loading.
    Flat {
        high: Vec<(i16, i16)>,
        low: Vec<i32>,
    },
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
        let next = prefix((y, x));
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

    /// One block costs as much as two high pairs.
    fn saves_space(&self) -> bool {
        self.len - self.high.len() > 2 * self.blocks.len()
    }

    fn finish(mut self, low: Vec<i32>) -> Points {
        if self.saves_space() {
            self.high.shrink_to_fit();
            return Points::Packed {
                blocks: self.blocks,
                high: self.high,
                low,
            };
        }
        // A run starts at or after its own index. Expanding towards
        // the front cannot overwrite any high word still needed. If
        // every point starts a run the two buffers are already final.
        if self.high.len() < self.len {
            self.high.reserve_exact(self.len - self.high.len());
            self.high.resize(self.len, (0, 0));
            for i in (0..self.len).rev() {
                let from = run(&self.blocks, i);
                if from == i {
                    break;
                }
                self.high[i] = self.high[from];
            }
        }
        Points::Flat {
            high: self.high,
            low,
        }
    }
}

#[inline]
fn run(blocks: &[(u32, u32)], i: usize) -> usize {
    let (first, changes) = blocks[i / 32];
    // Count changes at or before this point, including bit 31.
    let rank = (changes << (31 - (i % 32))).count_ones();
    (first + rank) as usize
}

#[inline]
fn join((a, b): (i16, i16), low: i32) -> Point {
    let y = (low as u32 >> 16) as u16;
    let x = low as u16;
    (
        (i32::from(a) << 16) | i32::from(y),
        (i32::from(b) << 16) | i32::from(x),
    )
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
        if points.len() > u32::MAX as usize || !worth_packing(points) {
            return;
        }
        let mut encoder = Encoder::new(points.len());
        let low = points.iter().map(|&(y, x)| encoder.push(y, x)).collect();
        debug_assert!(encoder.saves_space());
        *self = encoder.finish(low);
    }

    pub(in crate::street) fn len(&self) -> usize {
        match self {
            Self::Plain(points) => points.len(),
            Self::Flat { low, .. } | Self::Packed { low, .. } => low.len(),
        }
    }

    pub(in crate::street) fn range(
        &self,
        start: usize,
        end: usize,
    ) -> impl Iterator<Item = Point> + '_ {
        (start..end).map(|i| match self {
            Self::Plain(points) => points[i],
            Self::Flat { high, low } => join(high[i], low[i]),
            Self::Packed { blocks, high, low } => join(high[run(blocks, i)], low[i]),
        })
    }

    pub(in crate::street) fn iter(&self) -> impl Iterator<Item = Point> + '_ {
        self.range(0, self.len())
    }

    pub(crate) fn edit(&mut self) -> &mut Vec<Point> {
        if !matches!(self, Self::Plain(_)) {
            *self = Self::Plain(self.iter().collect());
        }
        let Self::Plain(values) = self else {
            unreachable!()
        };
        values
    }
}
