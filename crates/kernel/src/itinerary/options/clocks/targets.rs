//! Cache exit walks and one set of optimistic reverse bounds per worker.
use super::{
    key, Bounds, HashMap, Key, Point, RouteError, Shared, StopLeg, StopPaths, ViaOrders,
    MAX_LEG_BYTES,
};

const MAX_EXITS: usize = 1024;

/// No walk trees survive the current origin. A worker retains the first
/// bounded set of egress stop clocks under this dispatch's walking policy.
#[derive(Default)]
pub(super) struct Exits {
    entries: HashMap<Key, Box<[StopLeg]>>,
    bytes: usize,
    scratch: Vec<StopLeg>,
}

impl Exits {
    pub(super) fn get<'a>(
        &'a mut self,
        grid: Option<&'a super::grid::Grid>,
        paths: StopPaths<'_, '_>,
        d: Point,
        scratch: &mut Vec<u32>,
    ) -> Result<&'a [StopLeg], RouteError> {
        if let Some(grid) = grid {
            return Ok(&grid.exit(d).legs);
        }
        use std::collections::hash_map::Entry;
        let space = self.entries.len() < MAX_EXITS;
        Ok(match self.entries.entry(key(d)) {
            Entry::Occupied(hit) => hit.into_mut(),
            Entry::Vacant(slot) => {
                let (_, _, legs) = paths.egress(d, scratch, &mut ViaOrders::as_stated())?;
                let bytes = std::mem::size_of_val(legs.as_slice());
                if space && bytes <= MAX_LEG_BYTES - self.bytes {
                    self.bytes += bytes;
                    slot.insert(legs.into_boxed_slice())
                } else {
                    self.scratch = legs;
                    &self.scratch
                }
            }
        })
    }
}

/// Reverse bounds to any destination in the group. One set per
/// worker, reused only when every requested exit is identical.
pub(super) struct Targets {
    keys: Vec<Key>,
    pub(super) bounds: Bounds,
}

impl Targets {
    pub(super) fn matches(&self, indices: &[usize], points: &[Point]) -> bool {
        self.keys
            .iter()
            .copied()
            .eq(indices.iter().map(|&i| key(points[i])))
    }

    pub(super) fn prepare(
        sh: &Shared,
        paths: StopPaths<'_, '_>,
        indices: &[usize],
        points: &[Point],
        grid: Option<&super::grid::Grid>,
        exits: &mut Exits,
        splits: &mut Vec<u32>,
    ) -> Result<Self, RouteError> {
        let sn = sh.search_net.as_ref().expect("transit search");
        let mut keys = Vec::with_capacity(indices.len());
        let mut best = vec![i32::MAX; sn.layer.n_stops()];
        for &i in indices {
            sh.p.cancel.check()?;
            let d = points[i];
            keys.push(key(d));
            for leg in exits.get(grid, paths, d, splits)? {
                let t = &mut best[leg.stop as usize];
                *t = (*t).min(leg.secs);
            }
        }
        let legs: Vec<_> = best
            .into_iter()
            .enumerate()
            .filter(|&(_, secs)| secs < i32::MAX)
            .map(|(stop, secs)| StopLeg {
                stop: stop as u32,
                secs,
                walk: secs,
            })
            .collect();
        Ok(Self {
            keys,
            bounds: Bounds::new(sn, &legs),
        })
    }
}

/// Measured street seconds per directed stop pair within one dispatch.
/// This memo never applies a refinement to an unrelated journey.
#[derive(Default)]
pub(super) struct TransferWalks(HashMap<(u32, u32), i32>);

impl TransferWalks {
    pub(super) fn time(&mut self, planner: &super::super::Planner<'_>, from: u32, to: u32) -> i32 {
        let key = (from, to);
        if let Some(&time) = self.0.get(&key) {
            return time;
        }
        let time = planner
            .transfer_path(from, to)
            .map_or(i32::MAX, |(router, last)| router.states[last as usize].dur);
        if self.0.len() < MAX_EXITS {
            self.0.insert(key, time);
        }
        time
    }
}
