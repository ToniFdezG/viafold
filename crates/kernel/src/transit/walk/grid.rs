// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Walk from reachable stops to grid cells after the timetable search.
//! Direct times, stop arrivals and sample minima belong to one origin.
//! Only the final walking durations can be shared across origins.

mod rows;
#[cfg(test)]
mod tests;

use super::{egress_cost, stop_envelope, WalkScratch, EGRESS_LIMIT_MM};
use crate::isochrone::linkage::Links;
use crate::street::router::worker_threads;
use crate::transit::{raptor::StopTimes, TransitLayer};
use crate::{CancelToken, RouteError, StreetNetwork, TransitParams, WebMercatorGrid};
use rows::Walks;
use std::ops::Range;

/// All origins of this query use the same network, grid links,
/// walking policy and cancellation token. Nothing survives the query.
pub(in crate::transit) struct WalkGrid<'a> {
    layer: &'a TransitLayer,
    net: &'a StreetNetwork,
    grid: WebMercatorGrid,
    links: Links,
    walk_mms: i32,
    max_walk_s: i32,
    max_trip_s: i32,
    cancel: &'a CancelToken,
    walks: Option<Walks>,
}

const SHARED_BYTES: usize = 8 * 1024 * 1024;

/// Grids have at most five million cells. Keep durations in whole
/// seconds after applying every edge cost and the final partial edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Hit {
    cell: u32,
    seconds: i32,
}

/// The stop's rectangular envelope is clipped to the grid. A tile may
/// cover only part of the rectangle. Such a walk is never shared.
#[derive(Clone, Copy)]
struct Window {
    width: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

impl Window {
    fn overlaps(&self, tile: &Range<usize>) -> bool {
        self.y0 * self.width + self.x0 < tile.end && self.y1 * self.width + self.x1 >= tile.start
    }

    fn complete_size(&self, tile: &Range<usize>) -> Option<usize> {
        (self.y0 * self.width + self.x0 >= tile.start && self.y1 * self.width + self.x1 < tile.end)
            .then(|| (self.y1 - self.y0 + 1) * (self.x1 - self.x0 + 1))
    }

    fn rows(self, tile: &Range<usize>) -> impl Iterator<Item = Range<usize>> {
        let (start, end) = (tile.start, tile.end);
        let first = self.y0.max(start / self.width);
        let last = self.y1.min((end - 1) / self.width);
        (first..=last).map(move |y| {
            let at = y * self.width;
            (at + self.x0).max(start)..(at + self.x1 + 1).min(end)
        })
    }
}

impl<'a> WalkGrid<'a> {
    pub(in crate::transit) fn new(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        grid: WebMercatorGrid,
        links: Links,
        origins: usize,
        walk_mms: i32,
        p: &'a TransitParams,
    ) -> Self {
        let walks = if origins > 1 && p.max_walk_time <= p.max_trip_duration {
            let workers = worker_threads(p.n_threads, origins);
            Walks::new(layer.n_stops(), workers, SHARED_BYTES)
        } else {
            None
        };
        Self {
            net,
            layer,
            grid,
            links,
            walks,
            walk_mms,
            max_walk_s: p.max_walk_time * 60,
            max_trip_s: p.max_trip_duration * 60,
            cancel: &p.cancel,
        }
    }

    /// Hold at most 32 MiB of sample durations per worker, or one
    /// cell for unusually large sample counts in native queries.
    pub(in crate::transit) fn run(
        &self,
        arrivals: &StopTimes,
        direct: &[i32],
        mut emit: impl FnMut(usize, &mut [i32]),
    ) -> Result<(), RouteError> {
        self.run_blocks(arrivals, direct, 8_388_608, &mut emit)
    }

    pub(super) fn run_blocks(
        &self,
        arrivals: &StopTimes,
        direct: &[i32],
        budget: usize,
        emit: &mut impl FnMut(usize, &mut [i32]),
    ) -> Result<(), RouteError> {
        let n = arrivals.n_iterations();
        self.cancel.check()?;
        if n == 0 {
            return Ok(());
        }
        let block = (budget / n).max(1);
        let mut values = Vec::with_capacity(direct.len().min(block) * n);
        let mut scratch = None;
        let start_stop = self.walks.as_ref().map_or(0, Walks::first);
        for (i, cells) in direct.chunks(block).enumerate() {
            let start = i * block;
            let tile = start..start + cells.len();
            values.clear();
            for (index, &d) in cells.iter().enumerate() {
                self.cancel.check_every(index, 1024)?;
                values.resize(values.len() + n, d);
            }
            for s in (start_stop..self.layer.stop_vertex.len()).chain(0..start_stop) {
                self.cancel.check()?;
                let first = arrivals.min(s);
                if self.layer.stop_vertex[s] < 0 || first >= self.max_trip_s {
                    continue;
                }
                let times = arrivals.get(s);
                self.visit(s, first, &tile, &mut scratch, |hit| {
                    let k = (hit.cell as usize - start) * n;
                    for (dst, &t) in values[k..k + n].iter_mut().zip(times) {
                        let candidate = t.saturating_add(hit.seconds);
                        if candidate < self.max_trip_s && candidate < *dst {
                            *dst = candidate;
                        }
                    }
                })?;
            }
            for (j, tt) in values.chunks_exact_mut(n).enumerate() {
                self.cancel.check()?;
                emit(start + j, tt);
            }
        }
        self.cancel.check()
    }

    fn visit(
        &self,
        stop: usize,
        first: i32,
        tile: &Range<usize>,
        scratch: &mut Option<WalkScratch>,
        mut record: impl FnMut(Hit),
    ) -> Result<(), RouteError> {
        let grid = self.grid;
        let Some(((y0, y1), (x0, x1))) =
            grid.cells_in_envelope(stop_envelope(self.layer, self.net, stop))
        else {
            return Ok(());
        };
        let window = Window {
            width: grid.width() as usize,
            x0,
            x1,
            y0,
            y1,
        };
        if !window.overlaps(tile) {
            return Ok(());
        }
        // Every sample takes at least 'first' seconds to reach the stop.
        // Share only searches that used the whole walking budget.
        let seconds = self.max_walk_s.min(self.max_trip_s - first);
        if seconds == self.max_walk_s {
            if let (Some(walks), Some(cells)) = (&self.walks, window.complete_size(tile)) {
                if let Some(hits) = walks.get(stop, cells, |out| {
                    self.walk(stop, seconds, scratch, window.rows(tile), |hit| {
                        out.push(hit)
                    })
                })? {
                    for (index, &hit) in hits.iter().enumerate() {
                        self.cancel.check_every(index, 1024)?;
                        record(hit);
                    }
                    return Ok(());
                }
            }
        }
        self.walk(stop, seconds, scratch, window.rows(tile), record)
    }

    fn walk(
        &self,
        stop: usize,
        seconds: i32,
        scratch: &mut Option<WalkScratch>,
        rows: impl Iterator<Item = Range<usize>>,
        mut record: impl FnMut(Hit),
    ) -> Result<(), RouteError> {
        self.cancel.check()?;
        let scratch = scratch.get_or_insert_with(|| WalkScratch::new(self.net));
        scratch.walk_cost::<false>(
            self.net,
            &[(self.layer.stop_vertex[stop] as u32, 0)],
            EGRESS_LIMIT_MM,
            seconds.saturating_mul(self.walk_mms),
            self.walk_mms,
        );
        for row in rows {
            self.cancel.check()?;
            for j in row {
                self.cancel.check_every(j, 1024)?;
                let Some(sp) = self.links[j].as_ref() else {
                    continue;
                };
                let Some(mm) = egress_cost(
                    scratch.distance(sp.vertex0),
                    scratch.distance(sp.vertex1),
                    sp,
                ) else {
                    continue;
                };
                let e = mm / self.walk_mms;
                if e < seconds {
                    record(Hit {
                        cell: j as u32,
                        seconds: e,
                    });
                }
            }
        }
        Ok(())
    }
}
