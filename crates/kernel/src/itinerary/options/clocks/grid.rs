//! Retain only the directional stop clocks and direct walking seconds
//! of a dense batch. Street trees belong to the preparing worker and
//! disappear before timetable work. Sparse jobs use the pair solver.
mod cache;
use super::super::{workers, Router};
use super::{
    key, HashMap, Key, Origin, Point, RouteError, Shared, Split, StopLeg, StopPaths, ViaOrders,
    MAX_LEG_BYTES, MAX_ORIGINS,
};
use crate::itinerary::geom::off_street_s;
pub(in crate::itinerary::options) use cache::Recent;
use cache::{Policy, Walks};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Row {
    entrance: Option<u32>,
    split: Option<Split>,
    access: Origin,
    direct: Box<[Option<i32>]>,
}

pub(super) struct Column {
    entrance: Option<u32>,
    pub(super) split: Option<Split>,
    pub(super) legs: Arc<[StopLeg]>,
}

pub(super) struct Grid {
    rows: HashMap<Key, usize>,
    columns: HashMap<Key, usize>,
    walks: Arc<Walks>,
}

fn distinct(points: &[Point]) -> Option<Vec<Point>> {
    let mut keys = std::collections::HashSet::new();
    let mut out = Vec::new();
    for &p in points {
        if !p.0.is_finite() || !p.1.is_finite() {
            return None;
        }
        if keys.insert(key(p)) {
            if out.len() == MAX_ORIGINS {
                return None;
            }
            out.push(p);
        }
    }
    Some(out)
}

fn reserve(bytes: &AtomicUsize, legs: &[StopLeg]) -> bool {
    let n = size_of_val(legs);
    bytes
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |b| b.checked_sub(n))
        .is_ok()
}

/// Both matrix paths must charge the connector exactly once. The walk
/// covers the direct time limit and includes both partial-edge seeds.
pub(super) fn walk_seconds(
    sh: &Shared,
    walk: &mut Router,
    same: bool,
    split: Option<Split>,
    limit: i32,
) -> Option<i32> {
    if same {
        return walk.origin_split.map(|_| 0);
    }
    let ds = split?;
    let mut t = walk.walk_to_split(&ds)?;
    if !sh.ip.walk_intersections {
        t = t.saturating_add(off_street_s(&ds, sh.ip.req().walk));
    }
    (t <= limit).then_some(t)
}

/// The first stop ID identifies the entire group of entrances sharing a
/// coordinate on this immutable layer. Nearby points can have equal splits.
fn entrance(sh: &Shared, point: Point) -> Option<u32> {
    if !sh.ip.exact_entrances {
        return None;
    }
    sh.layer?.entrances_at(point).first().copied()
}

impl Grid {
    /// Index exact coordinate bits. Never expand sparse input to a
    /// larger product. Bound the direct clocks and each set of stop legs
    /// independently of query size and the number of workers.
    pub(super) fn prepare(
        sh: &Shared,
        origins: &[Point],
        destinations: &[Point],
        limit: i32,
    ) -> Result<Option<Self>, RouteError> {
        let Some(from) = distinct(origins) else {
            return Ok(None);
        };
        let Some(to) = distinct(destinations) else {
            return Ok(None);
        };
        let pairs = from.len() * to.len();
        if from.len() < 2
            || to.is_empty()
            || pairs > origins.len()
            || pairs > MAX_LEG_BYTES / size_of::<Option<i32>>()
        {
            return Ok(None);
        }
        // Point keys live only in this request. A later one can reuse
        // projections while still distinguishing coincident inputs.
        let indices = |points: &[Point]| {
            points
                .iter()
                .enumerate()
                .map(|(i, &p)| (key(p), i))
                .collect()
        };
        let grid = |walks| Self {
            rows: indices(&from),
            columns: indices(&to),
            walks,
        };
        let policy = Policy::new(sh, limit);
        if let Some(cache) = sh.grid {
            if let Some(walks) = cache.find(sh, policy, &from, &to)? {
                return Ok(Some(grid(walks)));
            }
        }
        let paths = StopPaths::from_planner(
            sh.planner.as_ref().expect("transit planner"),
            sh.search_net.as_ref().expect("transit search"),
            None,
        );
        let remaining = AtomicUsize::new(MAX_LEG_BYTES);
        let exits = workers(sh, to.len(), |index, worker| {
            let d = to[index];
            let (_, split, legs) =
                paths.egress(d, &mut worker.splits, &mut ViaOrders::as_stated())?;
            Ok(reserve(&remaining, &legs).then(|| Column {
                entrance: entrance(sh, d),
                split,
                legs: legs.into(),
            }))
        });
        let columns = match exits {
            Ok(items) => items.into_iter().collect::<Option<Box<[_]>>>(),
            // The individual solver may never use this exit (for
            // example when all origins lack transit access).
            Err(RouteError::Invalid(_)) => None,
            Err(error) => return Err(error),
        };
        let Some(columns) = columns else {
            return Ok(None);
        };
        let remaining = AtomicUsize::new(MAX_LEG_BYTES);
        let rows = workers(sh, from.len(), |i, worker| {
            let o = from[i];
            let (mut walk, legs) = paths.access(o, &mut worker.splits, &mut ViaOrders::as_stated());
            if !reserve(&remaining, &legs) {
                return Ok(None);
            }
            let mut direct = Vec::with_capacity(to.len());
            for col in &columns {
                sh.p.cancel.check()?;
                // Always compute the nonstationary path. Equal raw
                // points are checked at lookup, after projection reuse.
                direct.push(walk_seconds(sh, &mut walk.street, false, col.split, limit));
            }
            let access = Origin {
                legs: legs.into_boxed_slice(),
                area: None,
            };
            Ok(Some(Row {
                entrance: entrance(sh, o),
                split: walk.street.origin_split,
                access,
                direct: direct.into_boxed_slice(),
            }))
        })?;
        let rows = rows.into_iter().collect::<Option<Box<[_]>>>();
        let Some(rows) = rows else { return Ok(None) };
        let walks = Arc::new(Walks {
            policy,
            rows,
            columns,
        });
        sh.p.cancel.check()?;
        if let Some(cache) = sh.grid {
            cache.keep(&walks);
        }
        Ok(Some(grid(walks)))
    }

    pub(super) fn access(&self, o: Point) -> &Origin {
        &self.walks.rows[self.rows[&key(o)]].access
    }

    pub(super) fn direct(&self, o: Point, d: Point) -> Option<i32> {
        let row = &self.walks.rows[self.rows[&key(o)]];
        if o == d {
            return row.split.map(|_| 0);
        }
        row.direct[self.columns[&key(d)]]
    }

    pub(super) fn exit(&self, d: Point) -> &Column {
        &self.walks.columns[self.columns[&key(d)]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_identity_and_leg_budgets_are_exact() {
        let p = (1.0, 0.0);
        let q = (1.0, -0.0);
        let r = (1.0, f64::EPSILON);
        assert_eq!(distinct(&[p, p, q, r, q]).unwrap().len(), 3);
        assert!(distinct(&[(1.0, f64::NAN)]).is_none());
        let points: Vec<_> = (0..=MAX_ORIGINS).map(|i| (1.0, i as f64 / 100.0)).collect();
        assert!(distinct(&points).is_none());
        let bytes = AtomicUsize::new(size_of::<StopLeg>());
        let legs = [StopLeg {
            stop: 0,
            secs: 1,
            walk: 1,
        }];
        assert!(reserve(&bytes, &legs));
        assert!(!reserve(&bytes, &legs));
        assert!(reserve(&bytes, &[]));
    }
}
