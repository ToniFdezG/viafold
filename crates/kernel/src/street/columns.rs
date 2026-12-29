//! Exact in-memory representations for cold attributes of street pairs.
//! The wire format always uses i64 IDs and two u32 columns for the ranges.

/// Both OSM IDs and negative station keys share this column. Promote the
/// whole column on the first ID outside i32, including in a derived graph.
#[derive(Clone, Debug)]
pub(crate) enum WayIds {
    Small(Vec<i32>),
    Wide(Vec<i64>),
}

impl Default for WayIds {
    fn default() -> Self {
        Self::Small(Vec::new())
    }
}

impl From<Vec<i64>> for WayIds {
    fn from(values: Vec<i64>) -> Self {
        if values.iter().all(|&id| i32::try_from(id).is_ok()) {
            Self::Small(values.iter().map(|&id| id as i32).collect())
        } else {
            Self::Wide(values)
        }
    }
}

impl WayIds {
    pub(super) fn push(&mut self, id: i64) {
        match self {
            Self::Small(values) => {
                if let Ok(small) = i32::try_from(id) {
                    values.push(small);
                } else {
                    let mut wide = Vec::with_capacity(values.len() + 1);
                    wide.extend(values.iter().copied().map(i64::from));
                    wide.push(id);
                    *self = Self::Wide(wide);
                }
            }
            Self::Wide(values) => values.push(id),
        }
    }

    #[inline]
    pub(crate) fn get(&self, pair: usize) -> i64 {
        match self {
            Self::Small(ids) => i64::from(ids[pair]),
            Self::Wide(ids) => ids[pair],
        }
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = i64> + '_ {
        let n = match self {
            Self::Small(ids) => ids.len(),
            Self::Wide(ids) => ids.len(),
        };
        (0..n).map(|pair| self.get(pair))
    }
}

type Span = (u32, u32);

/// A build or a split can replace any range. Once the network is ready,
/// pack the start and length into 31 bits when possible. A high bit marks
/// an index into a separate list of full ranges. At most i32::MAX street
/// pairs are allowed. No assumption about range order or overlap is needed.
#[derive(Clone, Debug)]
pub(crate) enum Spans {
    Plain(Vec<Span>),
    Packed {
        start_bits: u32,
        words: Vec<u32>,
        exceptions: Vec<Span>,
    },
}

const EXCEPTION: u32 = 1 << 31;

impl Default for Spans {
    fn default() -> Self {
        Self::Plain(Vec::new())
    }
}

impl Spans {
    /// Called only on ordered endpoints that have passed validation.
    pub(crate) fn compact(&mut self) {
        let Self::Plain(ranges) = self else { return };
        let largest = ranges.iter().map(|&(a, _)| a).max().unwrap_or(0);
        let start_bits = u32::BITS - largest.leading_zeros();
        if start_bits >= 31 || ranges.is_empty() {
            return;
        }
        let limit = EXCEPTION >> start_bits;
        let overflow = ranges.iter().filter(|&&(a, b)| b - a >= limit).count();
        if overflow >= ranges.len().div_ceil(2) {
            return;
        }
        let mut words = Vec::with_capacity(ranges.len());
        let mut exceptions = Vec::with_capacity(overflow);
        for &(start, end) in ranges.iter() {
            let len = end - start;
            if len < limit {
                words.push(start | (len << start_bits));
            } else {
                words.push(EXCEPTION | exceptions.len() as u32);
                exceptions.push((start, end));
            }
        }
        *self = Self::Packed {
            start_bits,
            words,
            exceptions,
        };
    }

    #[inline]
    pub(super) fn get(&self, k: usize) -> Span {
        match self {
            Self::Plain(ranges) => ranges[k],
            Self::Packed {
                start_bits,
                words,
                exceptions,
            } => {
                let w = words[k];
                if w >= EXCEPTION {
                    exceptions[(w - EXCEPTION) as usize]
                } else {
                    let start = w & ((1 << start_bits) - 1);
                    (start, start + (w >> start_bits))
                }
            }
        }
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = Span> + '_ {
        let n = match self {
            Self::Plain(ranges) => ranges.len(),
            Self::Packed { words, .. } => words.len(),
        };
        (0..n).map(|pair| self.get(pair))
    }

    /// The first geometry edit on a scenario's private copy restores
    /// mutable pairs. Its source graph remains compact.
    pub(crate) fn edit(&mut self) -> &mut Vec<Span> {
        if let Self::Packed { .. } = self {
            *self = Self::Plain(self.iter().collect());
        }
        let Self::Plain(values) = self else {
            unreachable!()
        };
        values
    }
}

mod points;
pub(super) use points::Points;

#[cfg(test)]
mod tests;
