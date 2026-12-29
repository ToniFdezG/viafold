//! Exact distance and time labels for full and short-lived walking searches.
//! The sparse representation allocates a block on its first write. All blocks
//! start fresh at the next origin. No distance or connector state is discarded
//! during a search.
use std::ops::{Index, IndexMut};

type Cost = [i32; 2];
const UNREACHED: Cost = [i32::MAX; 2];

pub(in crate::transit) trait Labels: IndexMut<usize, Output = Cost> {
    fn new(vertices: usize) -> Self;
    fn reset(&mut self, touched: &[u32]);
}

impl Labels for Vec<Cost> {
    fn new(vertices: usize) -> Self {
        vec![UNREACHED; vertices]
    }
    fn reset(&mut self, touched: &[u32]) {
        for &v in touched {
            self[v as usize] = UNREACHED;
        }
    }
}

// One 32-bit directory entry per 512 bytes of possible labels.
// Every vertex index fits in u32, so a block ordinal cannot reach MAX.
const BLOCK: usize = 512 / size_of::<Cost>();
type Block = [Cost; BLOCK];
pub(in crate::transit) struct Pages {
    position: Vec<u32>,
    used: Vec<u32>,
    blocks: Vec<Block>,
}

impl Labels for Pages {
    fn new(n: usize) -> Self {
        Self {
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
impl Index<usize> for Pages {
    type Output = Cost;
    #[inline]
    fn index(&self, v: usize) -> &Cost {
        let p = self.position[v / BLOCK];
        if p == u32::MAX {
            &UNREACHED
        } else {
            &self.blocks[p as usize][v % BLOCK]
        }
    }
}
impl IndexMut<usize> for Pages {
    #[inline]
    fn index_mut(&mut self, v: usize) -> &mut Cost {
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
            self.blocks.push([UNREACHED; BLOCK]);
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
}
