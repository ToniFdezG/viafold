//! Range addition over occupied stop intervals. Removing a large weight
//! by subtraction can erase smaller passengers still on board. Recompute
//! sums of active intervals instead. No storage is indexed by the largest
//! stop number or by all trips in the network.
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Flow {
    spans: BTreeMap<(u32, u32), f64>,
}

impl Flow {
    /// Returns true for the first observation of this interval.
    pub(super) fn add(&mut self, from: u32, to: u32, passengers: f64) -> bool {
        debug_assert!(from < to && passengers > 0.);
        let slot = self.spans.entry((from, to)).or_default();
        let new = *slot == 0.;
        *slot += passengers;
        new
    }

    /// Issue each occupied segment exactly once, in pattern order.
    pub(super) fn visit(
        self,
        mut emit: impl FnMut(u32, f64) -> Result<(), String>,
    ) -> Result<(), String> {
        self.ranges(|from, to, load| {
            for pos in from..to {
                emit(pos, load)?;
            }
            Ok(())
        })
    }

    /// Issue nonempty half-open ranges between boarding or alighting
    /// events. A capacity summary can account for an entire span at once.
    pub(super) fn ranges(
        self,
        mut emit: impl FnMut(u32, u32, f64) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.spans.len() == 1 {
            let ((from, to), weight) = self.spans.into_iter().next().unwrap();
            return emit(from, to, weight);
        }
        let count = self.spans.len();
        let mut events = Vec::with_capacity(2 * count);
        for (i, ((from, to), weight)) in self.spans.into_iter().enumerate() {
            events.push((from, i, weight));
            events.push((to, i, 0.));
        }
        events.sort_unstable_by_key(|e| (e.0, e.1));
        let mut sums = vec![0.; 2 * count];
        let mut last = 0;
        for (pos, i, weight) in events {
            if last < pos && sums[1] > 0. {
                emit(last, pos, sums[1])?;
            }
            let mut k = count + i;
            sums[k] = weight;
            while k > 1 {
                k /= 2;
                sums[k] = sums[2 * k] + sums[2 * k + 1];
            }
            last = pos;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_groups_survive_between_large_departing_groups() {
        let mut flow = Flow::default();
        for (a, b, w) in [(0, 2, 1e30), (1, 4, 0.01), (3, 6, 1e30), (10, 11, 0.5)] {
            flow.add(a, b, w);
        }
        let mut rows = Vec::new();
        flow.visit(|i, w| {
            rows.push((i, w));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            rows,
            [
                (0, 1e30),
                (1, 1e30),
                (2, 0.01),
                (3, 1e30),
                (4, 1e30),
                (5, 1e30),
                (10, 0.5)
            ]
        );
    }

    #[test]
    fn compare_with_explicit_loading_including_repeats_and_empty_stretches() {
        let mut seed = 0x9a71_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        for _ in 0..1024 {
            let mut flow = Flow::default();
            let mut expected = [0.; 64];
            for _ in 0..(random() % 100) {
                let from = random() % 64;
                let to = from + 1 + random() % (64 - from);
                let weight = f64::from(1 + random() % 1000) / 8.;
                for load in &mut expected[from as usize..to as usize] {
                    *load += weight;
                }
                flow.add(from, to, weight);
            }
            let mut actual = [0.; 64];
            flow.visit(|p, w| {
                assert_eq!(actual[p as usize], 0.);
                actual[p as usize] = w;
                Ok(())
            })
            .unwrap();
            assert_eq!(actual, expected);
        }
    }
}
