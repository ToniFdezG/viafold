// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
/// A monotone integer queue. Equal keys leave in reverse insertion
/// order, including after redistribution. The restricted car search
/// uses its own priority queue for Java-compatible ties.
///
/// Use one key representation between clears. Signed keys are mapped
/// into unsigned order. No step should cost less than zero.
pub(crate) struct RadixHeap<T = u32> {
    /// Image of the last popped key; bucket `i > 0` holds keys whose highest
    /// bit differing from it is bit `i - 1`, bucket 0 keys equal to it.
    last: u32,
    /// One bit per nonempty bucket, including both ends of the u32 range.
    occupied: u64,
    buckets: [Vec<(u32, T)>; 33],
}

impl<T> Default for RadixHeap<T> {
    fn default() -> Self {
        RadixHeap {
            last: 0,
            occupied: 0,
            buckets: std::array::from_fn(|_| Vec::new()),
        }
    }
}

impl<T: Copy> RadixHeap<T> {
    #[inline]
    fn key(t: i32) -> u32 {
        (t as u32) ^ 0x8000_0000
    }

    #[inline]
    fn bucket(&self, k: u32) -> usize {
        (32 - (k ^ self.last).leading_zeros()) as usize
    }

    pub(crate) fn clear(&mut self) {
        while self.occupied != 0 {
            self.buckets[self.occupied.trailing_zeros() as usize].clear();
            self.occupied &= self.occupied - 1;
        }
        self.last = 0;
    }

    #[inline]
    pub(crate) fn push(&mut self, t: i32, e: T) {
        // A key below the last popped one cannot come from a search with
        // non-negative steps; clamping keeps the queue consistent anyway.
        self.push_unsigned(Self::key(t), e);
    }

    /// Keep a full-width unsigned key for car landmark distances.
    /// A search must use one ordering for the lifetime of the queue.
    #[inline]
    pub(in crate::street) fn push_unsigned(&mut self, key: u32, e: T) {
        let k = key.max(self.last);
        let b = self.bucket(k);
        self.buckets[b].push((k, e));
        self.occupied |= 1 << b;
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<(i32, T)> {
        self.pop_unsigned()
            .map(|(k, e)| (((k ^ 0x8000_0000) as i32), e))
    }

    #[inline]
    pub(in crate::street) fn pop_unsigned(&mut self) -> Option<(u32, T)> {
        if self.occupied == 0 {
            return None;
        }
        let i = self.occupied.trailing_zeros() as usize;
        if i != 0 {
            // The first nonempty bucket contains the next key. Every
            // entry moves to a strictly lower bucket after rebasing.
            self.occupied &= self.occupied - 1;
            if self.buckets[i].len() == 1 {
                let next = self.buckets[i].pop().expect("occupied bucket");
                self.last = next.0;
                return Some(next);
            }
            let mut moved = std::mem::take(&mut self.buckets[i]);
            self.last = moved
                .iter()
                .map(|&(k, _)| k)
                .min()
                .expect("occupied bucket");
            for &(k, e) in &moved {
                let b = self.bucket(k);
                self.buckets[b].push((k, e));
                self.occupied |= 1 << b;
            }
            moved.clear();
            self.buckets[i] = moved;
        }
        let next = self.buckets[0].pop();
        if self.buckets[0].is_empty() {
            self.occupied &= !1;
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cmp::Reverse, collections::BinaryHeap};

    #[test]
    fn singleton_reuses_the_original_bucket() {
        let mut queue = RadixHeap::default();
        for n in 0..31 {
            queue.push_unsigned(1 << n, n);
            assert_eq!(queue.pop_unsigned(), Some((1 << n, n)));
            assert_eq!(queue.pop_unsigned(), None);
        }
        // A single key should never need a second allocation to pop.
        assert_eq!(queue.buckets[0].capacity(), 0);
    }

    #[test]
    fn full_width_keys_and_ties_match_a_binary_heap_after_clear() {
        let mut queue = RadixHeap::default();
        let mut reference = BinaryHeap::new();
        let mut seed = 0x5ca11_u32;
        let mut draw = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        for round in 0..48 {
            queue.clear();
            reference.clear();
            let mut last = 0;
            for step in 0..512 {
                if draw() % 4 == 0 {
                    let expected = reference.pop().map(|(Reverse(k), v)| (k, v));
                    assert_eq!(queue.pop_unsigned(), expected);
                    if let Some((key, _)) = expected {
                        last = key;
                    }
                } else {
                    let key = match step % 7 {
                        0 => last,
                        1 => u32::MAX,
                        2 => 0,
                        3 => 1 << (draw() % 32),
                        4 => last.saturating_add(draw() % 8),
                        _ => draw(),
                    };
                    let value = (step, draw());
                    queue.push_unsigned(key, value);
                    // A stale key is clamped. Equal times are last in,
                    // first out, including keys moved from higher buckets.
                    reference.push((Reverse(key.max(last)), value));
                }
            }
            if round % 2 == 0 {
                while let Some((Reverse(k), v)) = reference.pop() {
                    assert_eq!(queue.pop_unsigned(), Some((k, v)));
                }
                assert_eq!(queue.pop_unsigned(), None);
            }
        }
        queue.clear();
        for k in [i32::MAX, i32::MIN, 0, 1, -1, 42, -42] {
            queue.push(k, (k, 0));
        }
        for k in [i32::MIN, -42, -1, 0, 1, 42, i32::MAX] {
            assert_eq!(queue.pop(), Some((k, (k, 0))));
        }
        assert_eq!(queue.pop(), None);
    }
}
