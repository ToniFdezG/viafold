//! Exact fare dominance among boardings of the same active trip.
//!
//! Only riders boarding at their stop's last visit can participate.
//! Reboarding would change the fare or vehicle being compared.
//! See the proof on [`super::super::McRaptor::ride_timetable`].
use super::super::fare_no_worse;
use crate::fares::FareBounds;
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};

/// One four-byte index entry per active trip in the largest pattern.
/// Only trips that receive a boarding get a row.
#[derive(Default)]
pub(super) struct Offers {
    index: Vec<u32>,
    rows: Vec<Row>,
    used: usize,
}

/// Keep one fare inline. Allocate a list only when neither fare
/// dominates the other, for example when expiry and price disagree.
struct Row {
    rank: u32,
    first: FareBounds,
    others: Vec<FareBounds>,
}

impl Offers {
    /// Forget the previous pattern. Retain at most four additional
    /// incomparable fares per previously used slot between patterns.
    pub(super) fn start(&mut self, trips: usize, cancel: &CancelToken) -> Result<(), RouteError> {
        for (i, row) in self.rows[..self.used].iter_mut().enumerate() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            if row.others.capacity() > 4 {
                row.others = Vec::new();
            } else {
                row.others.clear();
            }
        }
        self.used = 0;
        if self.index.len() < trips {
            self.index.resize(trips, 0);
        }
        Ok(())
    }

    /// The index may still point to a previous pattern. Confirm both
    /// membership in the active prefix and the trip rank at that slot.
    #[inline]
    pub(super) fn covered(
        &mut self,
        rank: usize,
        fare: FareBounds,
        cancel: &CancelToken,
    ) -> Result<bool, RouteError> {
        let slot = self.index[rank] as usize;
        if slot < self.used && self.rows[slot].rank as usize == rank {
            self.rows[slot].covered(fare, cancel)
        } else {
            self.record_first(rank, fare);
            Ok(false)
        }
    }

    fn record_first(&mut self, rank: usize, fare: FareBounds) {
        let next = self.used;
        // A trip has at most one row, and active ranks fit in u32.
        self.index[rank] = next as u32;
        self.used += 1;
        if next == self.rows.len() {
            self.rows.push(Row {
                rank: rank as u32,
                first: fare,
                others: Vec::new(),
            });
        } else {
            let row = &mut self.rows[next];
            row.rank = rank as u32;
            row.first = fare;
        }
    }
}

impl Row {
    #[inline]
    fn covered(&mut self, fare: FareBounds, cancel: &CancelToken) -> Result<bool, RouteError> {
        if fare_no_worse(&self.first, &fare) {
            return Ok(true);
        }
        // Only existence matters. Visit in reverse so a swapped fare has
        // already been checked. Under exact arithmetic a fare that can
        // discard this candidate also dominates anything removed by it.
        for i in (0..self.others.len()).rev() {
            cancel.check_every(i + 1, RECORDS_PER_CHECK)?;
            if fare_no_worse(&self.others[i], &fare) {
                return Ok(true);
            }
            if fare_no_worse(&fare, &self.others[i]) {
                self.others.swap_remove(i);
            }
        }
        if fare_no_worse(&fare, &self.first) {
            self.first = fare;
        } else {
            self.others.push(fare);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
