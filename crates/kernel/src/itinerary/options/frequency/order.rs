//! Partition active boarding options by stop before ordering each row.
//! A sparse round can be cheaper to sort directly than to visit all stops.
use super::choice::Boarding;
use super::Result;
use crate::CancelToken;

#[derive(Default, Clone, Copy)]
struct Bucket {
    next: u32,
    end: u32,
}

#[derive(Default)]
pub(super) struct Order(Vec<Bucket>);

impl Order {
    pub fn sort(
        &mut self,
        stops: usize,
        entries: &mut [Boarding],
        cancel: &CancelToken,
    ) -> Result<()> {
        // Count and visit a bucket for each stop only when the two
        // linear passes fit the comparison work of a full sort.
        let n = entries.len();
        if n < 2 || stops * 2 > n * n.ilog2() as usize {
            entries.sort_unstable_by(Boarding::order);
            return cancel.check();
        }
        let buckets = &mut self.0;
        buckets.clear();
        buckets.resize(stops, Bucket::default());
        for b in entries.iter() {
            buckets[b.at as usize].end += 1;
        }
        let mut start = 0;
        for b in buckets.iter_mut() {
            b.next = start;
            b.end += start;
            start = b.end;
        }
        cancel.check()?;
        // Everything before next already belongs to that bucket. A
        // swap places at least one entry, so the loop is linear.
        let mut start = 0;
        for i in 0..buckets.len() {
            if i % 1024 == 0 {
                cancel.check()?;
            }
            let end = buckets[i].end;
            while buckets[i].next < end {
                let j = buckets[i].next as usize;
                let target = entries[j].at as usize;
                if target != i {
                    entries.swap(j, buckets[target].next as usize);
                }
                buckets[target].next += 1;
            }
            if end > start + 1 {
                entries[start as usize..end as usize].sort_unstable_by(Boarding::order);
            }
            start = end;
        }
        cancel.check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::itinerary::options::frequency::{
        choice::{Ride, END},
        ExpectedTime,
    };

    #[test]
    fn sparse_and_dense_rows_keep_the_full_order_after_reuse() {
        let cancel = CancelToken::new();
        let mut order = Order::default();
        let mut seed = 2147483647u32;
        let mut draw = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 8
        };
        for stops in [1, 97, 16384, 3, 200, 7] {
            for n in [0, 1, 2, 47, 1587, 30001] {
                let mut row: Vec<_> = (0..n)
                    .map(|i| Boarding {
                        at: if i % 3 == 0 { 0 } else { draw() % stops },
                        ride: Ride {
                            line: i / 5,
                            from: i % 5,
                            to: 6,
                            section: END,
                            next: END,
                            seconds: 0.,
                        },
                        cost: ExpectedTime {
                            walking_s: f64::from(draw() % 3),
                            riding_s: f64::from(draw() % 8),
                            boardings: 1.,
                            waiting_s: 0.,
                        },
                        count: 1.,
                    })
                    .collect();
                let mut reference = row.clone();
                reference.sort_unstable_by(Boarding::order);
                order.sort(stops as usize, &mut row, &cancel).unwrap();
                for (a, b) in row.iter().zip(reference) {
                    assert!(Boarding::order(a, &b).is_eq());
                }
            }
        }
        cancel.cancel();
        assert!(order.sort(1, &mut [], &cancel).is_err());
    }
}
