//! Exact distance and time labels for full and short-lived walking searches.
//! The sparse representation allocates a block on its first write. All blocks
//! start fresh at the next origin. No distance or connector state is discarded
//! during a search.
use std::ops::{Index, IndexMut};

type Pair = [i32; 2];
const UNREACHED: Pair = [i32::MAX; 2];

/// Keep stored costs ordered and reserve the maximum for an unreached
/// vertex. Edge pricing and heap arithmetic always use the full i32 range.
pub(in crate::transit) trait Label: Copy + Ord + Into<i32> {
    const UNREACHED: Self;
    fn encode(cost: i32) -> Self;
}

impl Label for i32 {
    const UNREACHED: Self = i32::MAX;
    fn encode(cost: i32) -> Self {
        cost
    }
}

impl Label for u16 {
    const UNREACHED: Self = u16::MAX;
    fn encode(cost: i32) -> Self {
        // Select compact storage only after checking both seeds and the
        // exclusive limit. A future caller must not silently wrap a cost.
        assert!((0..i32::from(u16::MAX)).contains(&cost));
        cost as u16
    }
}

/// One pair per vertex, indexed by whether the incoming edge was a link.
pub(in crate::transit) trait Labels:
    IndexMut<usize, Output = [Self::Value; 2]>
{
    type Value: Label;
    fn new(vertices: usize) -> Self;
    /// Dense searches supply their first visits. Paged searches can
    /// reset from the directory alone, including after a partial walk.
    fn reset(&mut self, touched: &[u32]);
}

impl Labels for Vec<Pair> {
    type Value = i32;
    fn new(vertices: usize) -> Self {
        vec![UNREACHED; vertices]
    }
    fn reset(&mut self, touched: &[u32]) {
        for &v in touched {
            self[v as usize] = UNREACHED;
        }
    }
}

// One directory entry per 64 vertices.
// Every vertex index fits in u32, so a block ordinal cannot reach MAX.
const BLOCK: usize = 64;
type Block<W> = [[W; 2]; BLOCK];
pub(in crate::transit) struct Pages<W = i32> {
    empty: [W; 2],
    position: Vec<u32>,
    used: Vec<u32>,
    blocks: Vec<Block<W>>,
}

impl<W: Label> Labels for Pages<W> {
    type Value = W;
    fn new(n: usize) -> Self {
        Self {
            empty: [W::UNREACHED; 2],
            position: vec![u32::MAX; n.div_ceil(BLOCK)],
            used: Vec::new(),
            blocks: Vec::new(),
        }
    }
    fn reset(&mut self, _: &[u32]) {
        for k in self.used.drain(..) {
            self.position[k as usize] = u32::MAX;
        }
        self.blocks.clear()
    }
}
impl<W: Label> Index<usize> for Pages<W> {
    type Output = [W; 2];
    #[inline]
    fn index(&self, v: usize) -> &[W; 2] {
        let p = self.position[v / BLOCK];
        if p == u32::MAX {
            &self.empty
        } else {
            &self.blocks[p as usize][v % BLOCK]
        }
    }
}
impl<W: Label> IndexMut<usize> for Pages<W> {
    #[inline]
    fn index_mut(&mut self, v: usize) -> &mut [W; 2] {
        let k = v / BLOCK;
        let total = self.position.len();
        let p = &mut self.position[k];
        if *p == u32::MAX {
            let len = self.blocks.len();
            // The final growth can be smaller than a doubling. Only
            // allocate as many blocks as the whole graph can address.
            if len == self.blocks.capacity() {
                let left = total - len;
                self.blocks.reserve_exact(len.max(1).min(left));
            }
            *p = len as u32;
            self.used.push(k as u32);
            self.blocks.push([self.empty; BLOCK]);
        }
        &mut self.blocks[*p as usize][v % BLOCK]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filling_the_last_block_keeps_the_allocation_within_the_directory() {
        // A non-power-of-two block count used to make Vec double the
        // block storage just to reach one more vertex.
        for n in [1, BLOCK, BLOCK + 1, 8 * BLOCK + 1, 32 * BLOCK + 7] {
            let mut labels = Pages::new(n);
            for offset in [0, 1, 0] {
                for v in (0..n).rev() {
                    assert_eq!(labels[v], UNREACHED);
                    labels[v][offset] = v as i32;
                }
                for v in 0..n {
                    assert_eq!(labels[v][offset], v as i32);
                    assert_eq!(labels[v][1 - offset], i32::MAX);
                }
                assert_eq!(labels.blocks.len(), n.div_ceil(BLOCK));
                assert!(labels.blocks.capacity() <= labels.position.len());
                labels.reset(&[]);
            }
        }
    }

    #[test]
    fn sparse_labels_never_reuse_an_old_link_state_or_allocate_on_read() {
        let n = BLOCK * 4096 + 1;
        let mut b = Pages::new(n);
        for k in 0..n {
            assert_eq!(b[k], UNREACHED)
        }
        assert!(b.blocks.is_empty());
        for v in [0, BLOCK - 1, BLOCK, n - 1] {
            b[v] = [v as i32, 0];
        }
        assert_eq!(b.blocks.len(), 3);
        b.reset(&[]);
        for v in [n - 1, BLOCK, BLOCK - 1, 0] {
            assert_eq!(b[v], UNREACHED);
            b[v][1] = 12;
            assert_eq!(b[v], [i32::MAX, 12]);
        }
        b.reset(&[]);
        assert!(b.blocks.is_empty());
    }

    #[test]
    fn short_blocks_keep_both_arrivals_and_reset_the_last_partial_block() {
        let mut pages = Pages::<u16>::new(BLOCK * 8 + 1);
        assert_eq!(size_of::<Block<u16>>(), 256);
        assert_eq!(size_of::<Block<i32>>(), 512);
        for link in [0, 1, 0] {
            for n in 0..=8 {
                let v = BLOCK * n;
                assert_eq!(pages[v], [u16::MAX; 2]);
                pages[v][link] = u16::MAX - 1;
                assert_eq!(pages[v][1 - link], u16::MAX);
                assert_eq!(pages[v][link], 65_534);
            }
            assert_eq!(pages.blocks.len(), 9);
            assert!(pages.blocks.capacity() <= pages.position.len());
            pages.reset(&[]);
            assert_eq!(pages[BLOCK * 8], [u16::MAX; 2]);
            assert!(pages.blocks.is_empty());
        }
    }
}
