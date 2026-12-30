//! Exact clock pairs for a trip. If all arrivals equal their departures,
//! both views borrow the same slice. Otherwise the two columns are
//! contiguous in a single allocation. Absolute clocks and signed template
//! offsets use identical storage and retain the whole i32 range.
use super::layer::{Pattern, TripSchedule};
use crate::saved::io::Column;
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};
use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub(crate) struct EventTimes {
    values: Box<[i32]>,
    /// Zero, or the number of calls when a separate departure column exists.
    departure_at: usize,
}

/// One borrowed block in the scheduled selection. With a validated
/// pattern length, arrivals are always the first n values and departures
/// the last n, even when both sets coincide.
#[derive(Clone, Copy)]
pub(super) struct TripClocks<'a>(&'a [i32]);

impl<'a> TripClocks<'a> {
    pub(super) fn arrival(self, pos: usize) -> i32 {
        self.0[pos]
    }

    pub(super) fn departures(self, stops: usize) -> &'a [i32] {
        &self.0[self.0.len() - stops..]
    }
}

impl EventTimes {
    pub(super) fn clocks(&self) -> TripClocks<'_> {
        TripClocks(&self.values)
    }

    pub(crate) fn new(mut arrivals: Vec<i32>, departures: Vec<i32>) -> Self {
        assert_eq!(arrivals.len(), departures.len());
        let departure_at = if arrivals == departures {
            0
        } else {
            let at = arrivals.len();
            arrivals.reserve_exact(at);
            arrivals.extend_from_slice(&departures);
            at
        };
        Self {
            values: arrivals.into_boxed_slice(),
            departure_at,
        }
    }

    /// The graph file stores both columns. Compare the validated encoded
    /// spans first, then decode directly into the final allocation.
    pub(super) fn decode(
        arrivals: &Column<'_, i32>,
        departures: &Column<'_, i32>,
        at: Range<usize>,
    ) -> Self {
        let departure_at = if arrivals.same_range(departures, at.clone()) {
            0
        } else {
            at.len()
        };
        let mut values = Vec::with_capacity(at.len() + departure_at);
        values.extend(arrivals.slice(at.clone()));
        if departure_at != 0 {
            values.extend(departures.slice(at));
        }
        Self {
            values: values.into_boxed_slice(),
            departure_at,
        }
    }

    #[inline]
    pub(super) fn arrivals(&self) -> &[i32] {
        &self.values[..self.values.len() - self.departure_at]
    }

    #[inline]
    pub(super) fn departures(&self) -> &[i32] {
        &self.values[self.departure_at..]
    }

    /// One clock at a validated stop position. The caller follows the
    /// pattern, whose length matches both columns.
    #[inline]
    pub(super) fn at(&self, pos: usize, departure: bool) -> i32 {
        debug_assert!(pos < self.arrivals().len());
        self.values[if departure {
            self.departure_at + pos
        } else {
            pos
        }]
    }

    /// The two views are identical whenever no independent departure
    /// column is stored. The converse need not hold after predictions.
    pub(crate) fn shared(&self) -> bool {
        self.departure_at == 0
    }

    /// The fare search scans trips at a single stop. Store active
    /// trips together by stop, retaining their original selection order.
    pub(super) fn by_stop(
        p: &Pattern,
        trips: &[u32],
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        cancel.check()?;
        if trips.is_empty() {
            return Ok(Self::default());
        }
        let n = p.stops.len();
        let too_large = || RouteError::Invalid("fare timetable exceeds available memory".into());
        let calls = n.checked_mul(trips.len()).ok_or_else(too_large)?;
        let mut separate = false;
        for block in trips.chunks(RECORDS_PER_CHECK) {
            if block.iter().any(|&t| !p.trips[t as usize].times.shared()) {
                separate = true;
                break;
            }
            cancel.check()?;
        }
        let departure_at = if separate { calls } else { 0 };
        let size = calls.checked_add(departure_at).ok_or_else(too_large)?;
        let mut values = Vec::new();
        values.try_reserve_exact(size).map_err(|_| too_large())?;
        for departure in [false, true] {
            if departure && !separate {
                break;
            }
            for pos in 0..n {
                cancel.check_every(pos, RECORDS_PER_CHECK)?;
                for (i, block) in trips.chunks(RECORDS_PER_CHECK).enumerate() {
                    if i != 0 {
                        cancel.check()?;
                    }
                    values.extend(
                        block
                            .iter()
                            .map(|&t| p.trips[t as usize].times.at(pos, departure)),
                    );
                }
            }
        }
        cancel.check()?;
        Ok(Self {
            values: values.into_boxed_slice(),
            departure_at,
        })
    }

    /// Shift a calendar or replace all values. Visit shared clocks once.
    pub(crate) fn stored_mut(&mut self) -> &mut [i32] {
        &mut self.values
    }

    /// Legacy graphs may need to shift both columns independently.
    pub(super) fn separate(&mut self) -> (&mut [i32], &mut [i32]) {
        if self.departure_at == 0 {
            self.departure_at = self.values.len();
            let mut values = Vec::with_capacity(2 * self.departure_at);
            values.extend_from_slice(&self.values);
            values.extend_from_slice(&self.values);
            self.values = values.into_boxed_slice();
        }
        self.values.split_at_mut(self.departure_at)
    }

    /// A prediction may introduce dwell at just one call. Expand before
    /// writing it. Earlier predictions and untouched later clocks survive.
    pub(crate) fn set(&mut self, pos: usize, arrival: i32, departure: i32) {
        if self.departure_at == 0 && arrival != departure {
            self.separate();
        }
        self.values[pos] = arrival;
        self.values[self.departure_at + pos] = departure;
    }
}

impl PartialEq for EventTimes {
    fn eq(&self, other: &Self) -> bool {
        self.arrivals() == other.arrivals() && self.departures() == other.departures()
    }
}
impl Eq for EventTimes {}

impl TripSchedule {
    /// Arrival at every stop in pattern order, in seconds.
    #[inline]
    pub(crate) fn arrivals(&self) -> &[i32] {
        self.times.arrivals()
    }

    /// Departure at every stop in pattern order, including dwell.
    #[inline]
    pub(crate) fn departures(&self) -> &[i32] {
        self.times.departures()
    }
}

#[cfg(test)]
mod tests;
