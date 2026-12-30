//! Assign a grid to each distinct order statistic. Published labels
//! keep their original multiplicity, even when two ranks coincide.

use crate::transit::matrix::percentile_index;
use crate::transit::raptor::UNREACHED;
use crate::RouteError;

#[derive(Debug, Clone)]
pub(super) struct Layers {
    pub(super) percentiles: Vec<i32>,
    offsets: Vec<usize>,
    ranks: Vec<usize>,
}

impl Layers {
    /// The caller validates both the percentiles and the number of samples.
    pub(super) fn new(percentiles: &[i32], samples: usize) -> Self {
        debug_assert!(samples > 0);
        let mut percentiles = percentiles.to_vec();
        percentiles.sort_unstable();
        let mut offsets = Vec::with_capacity(percentiles.len());
        let mut ranks = Vec::with_capacity(percentiles.len());
        for &p in &percentiles {
            let rank = percentile_index(p, samples).min(samples - 1);
            if ranks.last() != Some(&rank) {
                ranks.push(rank);
            }
            offsets.push(ranks.len() - 1);
        }
        Self {
            percentiles,
            offsets,
            ranks,
        }
    }

    pub(super) fn width(&self, cells: usize) -> Result<usize, RouteError> {
        cells
            .checked_mul(self.ranks.len())
            .ok_or_else(|| RouteError::Invalid("surface row exceeds available memory".into()))
    }

    pub(super) fn index(&self, origin: usize, k: usize) -> usize {
        origin * self.ranks.len() + self.offsets[k]
    }

    pub(super) fn repeats(&self, k: usize) -> bool {
        k > 0 && self.offsets[k - 1] == self.offsets[k]
    }

    /// The destination callback supplies either every draw or a single
    /// direct time. A direct time applies at every rank. An empty cell
    /// keeps the sentinel installed when allocating the output.
    pub(super) fn record(&self, row: &mut [i32], cells: usize, j: usize, times: &mut [i32]) {
        if times.iter().all(|&t| t == UNREACHED) {
            return;
        }
        times.sort_unstable();
        for (layer, &rank) in row.chunks_exact_mut(cells).zip(&self.ranks) {
            let seconds = times[rank.min(times.len() - 1)];
            if seconds == UNREACHED {
                break;
            }
            layer[j] = seconds / 60;
        }
    }
}
