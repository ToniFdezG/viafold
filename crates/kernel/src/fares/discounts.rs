// Transfer matching adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Directed two-ride prices. Resolve duplicate rules in input order once.
//! Full fares are a property of the type and need no copy per rule.
use crate::{CancelToken, RouteError};

/// Validated prices in cents are nonnegative, including zero.
const ABSENT: i32 = -1;

#[derive(Debug, Clone)]
pub(super) enum Discounts {
    Dense {
        width: usize,
        prices: Box<[i32]>,
    },
    Sparse {
        offsets: Box<[usize]>,
        rules: Box<[(u32, i32)]>,
    },
}

impl Discounts {
    pub(super) fn build(
        types: usize,
        cancel: &CancelToken,
        rows: impl ExactSizeIterator<Item = Result<(u32, u32, i32), RouteError>>,
    ) -> Result<Self, RouteError> {
        // Compare payload sizes before allocating the square. For a
        // sparse policy the work depends on the number of input rows.
        cancel.check()?;
        let rows = rows.enumerate().map(|(i, row)| {
            cancel.check_every(i + 1, 256)?;
            row
        });
        let pairs = types.checked_mul(types);
        let budget = rows.len().saturating_mul(size_of::<(u32, i32)>());
        if let Some(len) = pairs.filter(|&n| n <= budget / size_of::<i32>()) {
            let mut prices = vec![ABSENT; len];
            for rule in rows {
                let (from, to, price) = rule?;
                prices[from as usize * types + to as usize] = price;
            }
            cancel.check()?;
            return Ok(Self::Dense {
                width: types,
                prices: prices.into_boxed_slice(),
            });
        }

        let mut sorted = rows.collect::<Result<Vec<_>, _>>()?;
        // A later row for the same pair replaces the previous one.
        cancel.check()?;
        sorted.sort_by_key(|&(from, to, _)| (from, to));
        cancel.check()?;
        sorted.dedup_by(|later, earlier| {
            if (later.0, later.1) == (earlier.0, earlier.1) {
                earlier.2 = later.2;
                true
            } else {
                false
            }
        });
        let mut offsets = vec![0; types + 1];
        for (i, &(from, _, _)) in sorted.iter().enumerate() {
            cancel.check_every(i, 256)?;
            offsets[from as usize + 1] += 1;
        }
        for i in 0..types {
            cancel.check_every(i, 256)?;
            offsets[i + 1] += offsets[i];
        }
        let rules = sorted
            .into_iter()
            .map(|(_, to, cents)| (to, cents))
            .collect();
        cancel.check()?;
        Ok(Self::Sparse {
            offsets: offsets.into_boxed_slice(),
            rules,
        })
    }

    /// The price of both rides together, before the cap.
    pub(super) fn price(&self, first: u32, second: u32) -> Option<i32> {
        let i = first as usize;
        match self {
            Self::Dense { width, prices } => {
                let cents = prices[i * width + second as usize];
                (cents != ABSENT).then_some(cents)
            }
            Self::Sparse { offsets, rules } => {
                let row = &rules[offsets[i]..offsets[i + 1]];
                row.binary_search_by_key(&second, |r| r.0)
                    .ok()
                    .map(|k| row[k].1)
            }
        }
    }

    /// Visit each rule once, in increasing order of the second fare type.
    pub(super) fn outgoing(&self, first: usize) -> impl Iterator<Item = (usize, i32)> + '_ {
        let (dense, sparse): (&[i32], &[(u32, i32)]) = match self {
            Self::Dense { width, prices } => (&prices[first * width..(first + 1) * width], &[]),
            Self::Sparse { offsets, rules } => (&[], &rules[offsets[first]..offsets[first + 1]]),
        };
        dense
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, price)| price != ABSENT)
            .chain(sparse.iter().map(|&(to, price)| (to as usize, price)))
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        match self {
            Self::Dense { prices, .. } => size_of_val(&**prices),
            Self::Sparse { offsets, rules } => size_of_val(&**offsets) + size_of_val(&**rules),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_price_preparation_stops_consuming_rules() {
        for types in [32, 512] {
            let cancel = crate::CancelToken::new();
            let read = std::cell::Cell::new(0);
            let rules = (0..768u32).map(|i| {
                read.set(read.get() + 1);
                if i == 1 {
                    cancel.cancel();
                }
                Ok((i / types as u32, i % types as u32, 250))
            });
            let result = Discounts::build(types, &cancel, rules);
            assert!(read.get() <= 256, "read {} rules", read.get());
            assert!(matches!(result, Err(RouteError::Cancelled)));
        }
    }

    #[test]
    fn both_layouts_match_literal_last_assignment_for_every_pair() {
        let mut layouts = [0; 2];
        let mut seed = 59u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        for n in 1usize..=25 {
            let square = n * n;
            for count in [
                0,
                1,
                (square - 1) / 2,
                square.div_ceil(2),
                square,
                2 * square,
            ] {
                let mut expected = vec![vec![None; n]; n];
                let rows = (0..count).map(|k| {
                    let a = next() as usize % n;
                    let b = next() as usize % n;
                    let price = [0, 1, 299, i32::MAX, k as i32][k % 5];
                    expected[a][b] = Some(price);
                    Ok((a as u32, b as u32, price))
                });
                let table = Discounts::build(n, &CancelToken::new(), rows).unwrap();
                layouts[usize::from(matches!(table, Discounts::Dense { .. }))] += 1;
                for (i, row) in expected.iter().enumerate() {
                    let mut outgoing = table.outgoing(i);
                    for (j, &price) in row.iter().enumerate() {
                        assert_eq!(table.price(i as u32, j as u32), price);
                        if let Some(price) = price {
                            assert_eq!(outgoing.next(), Some((j, price)));
                        }
                    }
                    assert_eq!(outgoing.next(), None);
                }
            }
        }
        assert!(layouts.into_iter().all(|count| count > 0));
    }

    #[test]
    fn a_large_sparse_policy_keeps_the_final_directional_rule() {
        let n = 66_001;
        let rows = [(66_000, 0, 371), (0, 66_000, 123), (66_000, 0, 0)];
        let table = Discounts::build(n, &CancelToken::new(), rows.into_iter().map(Ok)).unwrap();
        assert_eq!(table.price(66_000, 0), Some(0));
        assert_eq!(table.price(0, 66_000), Some(123));
        assert_eq!(table.price(66_000, 66_000), None);
        assert_eq!(table.outgoing(65_999).next(), None);
        assert_eq!(table.bytes(), (n + 1) * size_of::<usize>() + 16);
    }
}
