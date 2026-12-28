//! Index only terminals from which a vehicle can depart. A one-way
//! shuttle should not allocate an idle vehicle record for every arrival.
use super::{reuse, Pool, Series};
use crate::TransitLayer;
use std::cmp::Reverse;
use std::collections::HashMap;

#[derive(Default)]
struct Stand {
    last: i32,
    pool: Pool,
}

pub(super) struct Terminals {
    links: Vec<(usize, Option<usize>)>,
    stands: Vec<Stand>,
    layover: u32,
}

impl Terminals {
    pub(super) fn new(
        layer: &TransitLayer,
        runs: &[Series],
        clusters: &HashMap<(u32, u32), u32>,
        layover: u32,
    ) -> Self {
        let key = |p: usize, stop: u32| {
            let r = layer.pattern_route[p];
            (r, clusters.get(&(r, stop)).copied().unwrap_or(stop))
        };
        let mut stands = Vec::new();
        let mut index = HashMap::new();
        let mut links = vec![(usize::MAX, None); layer.patterns.len()];
        for &s in runs {
            let p = s.pattern as usize;
            if links[p].0 == usize::MAX {
                let from = layer.patterns[p].stops[0];
                links[p].0 = *index.entry(key(p, from)).or_insert_with(|| {
                    let i = stands.len();
                    stands.push(Stand {
                        last: i32::MIN,
                        ..Default::default()
                    });
                    i
                });
            }
            let stand = &mut stands[links[p].0];
            stand.last = stand.last.max(s.last());
        }
        for (p, pair) in links.iter_mut().enumerate() {
            if pair.0 != usize::MAX {
                pair.1 = layer.patterns[p]
                    .stops
                    .last()
                    .and_then(|&stop| index.get(&key(p, stop)).copied());
            }
        }
        Self {
            links,
            stands,
            layover,
        }
    }

    pub(super) fn take(&mut self, pattern: usize, start: i32) -> Option<(i32, u32, u32)> {
        let source = self.links[pattern].0;
        reuse(&mut self.stands[source].pool, start, self.layover)
    }

    pub(super) fn park(&mut self, pattern: usize, next: (i32, u32, u32)) {
        if let Some(i) = self.links[pattern].1 {
            let stand = &mut self.stands[i];
            if i64::from(next.0) + i64::from(self.layover) <= i64::from(stand.last) {
                stand.pool.push(Reverse(next));
            }
        }
    }
}
