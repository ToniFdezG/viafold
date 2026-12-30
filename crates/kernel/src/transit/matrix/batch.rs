//! Fixed street inputs and a changing service clock. Indices refer to the
//! original immutable axes for the entire lifetime of this batch.
use super::{rows, Query, Scratch, TransitMatrix, TransitParams};
use crate::{Network, RouteError};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

const MAX_ORIGINS: usize = 4096;
const MAX_BYTES: usize = 1024 * 1024;

pub(super) enum AccessRow {
    Unlinked,
    Linked {
        direct: Box<[i32]>,
        stops: Box<[(u32, i32)]>,
    },
}

type Entry = OnceLock<AccessRow>;
#[derive(Default)]
struct Memo {
    rows: Vec<Entry>,
    remaining: AtomicUsize,
}

impl Memo {
    fn new(count: usize, bytes: usize) -> Self {
        let n = count.min(MAX_ORIGINS).min(bytes / size_of::<Entry>());
        Self {
            rows: (0..n).map(|_| OnceLock::new()).collect(),
            remaining: AtomicUsize::new(bytes - n * size_of::<Entry>()),
        }
    }

    fn slot(&self, index: usize) -> Option<Slot<'_>> {
        Some(Slot {
            row: self.rows.get(index)?,
            remaining: &self.remaining,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Slot<'a> {
    row: &'a Entry,
    remaining: &'a AtomicUsize,
}

impl<'a> Slot<'a> {
    pub(super) fn read(self) -> Option<&'a AccessRow> {
        self.row.get()
    }

    pub(super) fn save(self, linked: bool, direct: &[i32], stops: &[(u32, i32)]) {
        // Each worker owns a distinct input index. Claim the full row
        // before copying anything. On a miss, the caller still routes
        // using the complete scratch result and can recompute it later.
        if !linked {
            let _ = self.row.set(AccessRow::Unlinked);
            return;
        }
        let bytes = size_of_val(direct).saturating_add(size_of_val(stops));
        if self
            .remaining
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(bytes)
            })
            .is_ok()
        {
            let value = AccessRow::Linked {
                direct: direct.into(),
                stops: stops.into(),
            };
            if self.row.set(value).is_err() {
                self.remaining.fetch_add(bytes, Ordering::Relaxed);
            }
        }
    }
}

/// A sequence of independent transit matrices on the same origin and
/// destination axes. Built once for one network, mode, timetable, service
/// date, speed, transfer policy and sampling configuration. Only the
/// departure second and returned range of origin rows can change.
///
/// Street inputs and transfer data remain private to this operation.
/// Departure times may repeat or arrive out of order. Random draws use
/// the same rules as [individual matrices](crate::transit_travel_time_matrix).
pub struct TransitBatch<'a> {
    query: Query<'a>,
    origins: &'a [(f64, f64)],
    memo: Memo,
}

impl<'a> TransitBatch<'a> {
    /// Prepare point axes in (latitude, longitude) order. Validates the
    /// initial departure and builds the destination tables once.
    pub fn new(
        network: &'a Network,
        origins: &'a [(f64, f64)],
        destinations: &[(f64, f64)],
        p: &'a TransitParams,
    ) -> Result<Self, RouteError> {
        let (layer, data) = network.transit_parts()?;
        let tuned = network.at_speed(p.walk_speed, &p.cancel)?;
        let q = Query::new(
            network.street(),
            layer,
            tuned.as_ref().unwrap_or(data),
            destinations,
            p,
        )?;
        Ok(Self::single(q, origins))
    }

    pub(in crate::transit) fn single(query: Query<'a>, origins: &'a [(f64, f64)]) -> Self {
        Self {
            query,
            origins,
            memo: Memo::default(),
        }
    }

    /// Retain direct and stop access times across samples, for up to
    /// 4,096 origins and 1 MiB of index and row payload. Additional rows
    /// run normally. Useful when the same origin is requested repeatedly.
    pub fn reuse_access(mut self) -> Self {
        self.memo = Memo::new(self.origins.len(), MAX_BYTES);
        self
    }

    pub(in crate::transit) fn params(&self) -> &TransitParams {
        self.query.p
    }
    pub(in crate::transit) fn destinations(&self) -> usize {
        self.query.dest_splits.len()
    }

    pub(in crate::transit) fn select(
        &mut self,
        time: i32,
        rows: &Range<usize>,
    ) -> Result<(), RouteError> {
        self.query.p.cancel.check()?;
        if self.origins.get(rows.clone()).is_none() {
            return Err(RouteError::Invalid("invalid batch origin range".into()));
        }
        if time != self.query.departure {
            let q = &mut self.query;
            q.p.check_at(time).map_err(RouteError::Invalid)?;
            q.timetable.restrict_window(q.layer, time, q.p)?;
            q.departure = time;
        }
        Ok(())
    }

    pub(in crate::transit) fn route(
        &self,
        index: usize,
        scratch: &mut Scratch,
        record: impl FnMut(usize, &mut [i32]),
    ) -> Result<bool, RouteError> {
        self.query.route_with_access(
            self.origins[index],
            scratch,
            self.query.max_fare,
            self.memo.slot(index),
            record,
        )
    }

    /// Compute one departure window. The origin range is half-open.
    /// Returned origin indices are relative to the beginning of that range.
    pub fn matrix(
        &mut self,
        departure_s: i32,
        origins: Range<usize>,
    ) -> Result<TransitMatrix, RouteError> {
        self.select(departure_s, &origins)?;
        let p = self.params();
        let m = p.max_trip_duration;
        let mut percentiles = p.percentiles.clone();
        percentiles.sort_unstable();
        let nd = self.destinations();
        let np = percentiles.len();
        let width = nd
            .checked_mul(np)
            .ok_or_else(|| RouteError::Invalid("matrix row is too wide".into()))?;
        let minutes = rows::fill(p, origins.len(), width, None, |i, scratch, row| {
            self.route(origins.start + i, scratch, |j, tt| {
                tt.sort_unstable();
                let n = tt.len();
                for (slot, &pc) in row[j * np..(j + 1) * np].iter_mut().zip(&percentiles) {
                    let t = tt[super::percentile_index(pc, n).min(n - 1)];
                    if t != super::UNREACHED && t / 60 <= m {
                        *slot = Some((t / 60) as u32);
                    }
                }
            })?;
            Ok(())
        })?;
        Ok(TransitMatrix {
            n_origins: origins.len(),
            n_destinations: nd,
            percentiles,
            minutes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_destination_invalidates_single_and_multi_cell_rows() {
        let graph = crate::test_support::transfer_network();
        let (layer, data) = graph.transit_parts().unwrap();
        let point = (38.9, -77.05);
        for len in [1, 5] {
            let p = TransitParams {
                date: 20260715,
                departure_time: 28_500,
                time_window: 1,
                ..Default::default()
            };
            let query = Query::new(graph.street(), layer, data, &vec![point; len], &p).unwrap();
            let mut delivered = Vec::new();
            let result = query.route_origin(point, &mut Scratch::default(), |j, _| {
                delivered.push(j);
                p.cancel.cancel();
            });
            assert_eq!(delivered, [0]);
            assert_eq!(result, Err(RouteError::Cancelled));
        }
    }

    #[test]
    fn cancelled_origin_does_not_claim_a_batch_row() {
        let graph = crate::test_support::transfer_network();
        let points = [(38.9, -77.05), (0., 0.)];
        for priced in [false, true] {
            for cached in [false, true] {
                let p = TransitParams {
                    date: 20260715,
                    departure_time: 28_500,
                    time_window: 2,
                    seed: Some(1729),
                    fare_structure: priced.then(|| {
                        std::sync::Arc::new(
                            crate::setup_fare_structure(&graph, 2.50, "GENERIC").unwrap(),
                        )
                    }),
                    ..Default::default()
                };
                let mut batch = TransitBatch::new(&graph, &points, &points, &p)
                    .unwrap()
                    .reuse_access();
                let mut scratch = Scratch::default();
                if cached {
                    for index in 0..points.len() {
                        assert_eq!(
                            batch.route(index, &mut scratch, |_, _| {}).unwrap(),
                            index == 0
                        );
                    }
                }
                batch
                    .select(p.departure_time + 60, &(0..points.len()))
                    .unwrap();
                let initial = batch.memo.remaining.load(Ordering::Relaxed);
                // The worker has claimed an origin since the last cancellation check.
                p.cancel.cancel();
                for index in 0..points.len() {
                    let result = batch.route(index, &mut scratch, |_, _| panic!("cancelled row"));
                    assert_eq!(batch.memo.slot(index).unwrap().read().is_some(), cached);
                    assert_eq!(batch.memo.remaining.load(Ordering::Relaxed), initial);
                    assert_eq!(result, Err(RouteError::Cancelled));
                }
            }
        }
    }

    #[test]
    fn only_complete_rows_fit_and_negative_lookups_are_distinct() {
        let header = 3 * size_of::<Entry>();
        let m = Memo::new(3, header + 16);
        let full = m.slot(0).unwrap();
        let other = m.slot(1).unwrap();
        let miss = m.slot(2).unwrap();
        assert!(m.slot(3).is_none());
        assert!(miss.read().is_none());
        full.save(true, &[11, 22, 33], &[(12, 33)]);
        assert!(full.read().is_none());
        full.save(true, &[11, 22], &[(12, 33)]);
        other.save(true, &[42], &[]);
        assert!(other.read().is_none());
        miss.save(false, &[444], &[(12, 33)]);
        assert!(matches!(miss.read(), Some(AccessRow::Unlinked)));
        let Some(AccessRow::Linked { direct, stops }) = full.read() else {
            panic!("missing full row")
        };
        assert_eq!(&**direct, &[11, 22]);
        assert_eq!(&**stops, &[(12, 33)]);
        assert_eq!(m.remaining.load(Ordering::Relaxed), 0);
        let large = Memo::new(usize::MAX, MAX_BYTES);
        assert!(large.slot(MAX_ORIGINS).is_none());
        assert_eq!(
            large.rows.len() * size_of::<Entry>() + large.remaining.load(Ordering::Relaxed),
            MAX_BYTES
        );
        assert!(Memo::new(10, 0).slot(0).is_none());
    }

    #[test]
    fn concurrent_admission_never_exceeds_the_payload_budget() {
        let m = Memo::new(64, 64 * size_of::<Entry>() + 9 * 16);
        crate::sys::scoped(0..4, |lane| {
            for index in (lane..64).step_by(4) {
                m.slot(index)
                    .unwrap()
                    .save(true, &[index as i32, 0], &[(0, 1)]);
            }
        });
        assert_eq!(m.rows.iter().filter(|r| r.get().is_some()).count(), 9);
        assert_eq!(m.remaining.load(Ordering::Relaxed), 0);
    }
}
