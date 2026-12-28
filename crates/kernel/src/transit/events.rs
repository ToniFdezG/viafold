//! Exact clock pairs for a trip. If all arrivals equal their departures,
//! both views borrow the same slice. Otherwise the two columns are
//! contiguous in a single allocation. Absolute clocks and signed template
//! offsets use identical storage and retain the whole i32 range.
use super::layer::{Pattern, TripSchedule};
use crate::saved::io::Column;
use std::ops::Range;

pub(super) enum Order {
    Trip,
    Stop,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct EventTimes {
    values: Box<[i32]>,
    /// Zero, or the number of calls when a separate departure column exists.
    departure_at: usize,
}

impl EventTimes {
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

    /// Materialize active trips once, in the order required by each
    /// search. A single vehicle with dwell requires two full columns so
    /// that every scan can keep its original indexing and tie order.
    pub(super) fn table(p: &Pattern, trips: &[u32], order: Order) -> Self {
        let n = p.stops.len();
        let calls = n * trips.len();
        let separate = trips.iter().any(|&t| !p.trips[t as usize].times.shared());
        let departure_at = if separate { calls } else { 0 };
        let mut values = Vec::with_capacity(calls + departure_at);
        for departure in [false, true] {
            if departure && !separate {
                break;
            }
            match order {
                Order::Trip => {
                    for &t in trips {
                        let trip = &p.trips[t as usize];
                        values.extend_from_slice(if departure {
                            trip.departures()
                        } else {
                            trip.arrivals()
                        });
                    }
                }
                Order::Stop => {
                    for pos in 0..n {
                        values.extend(
                            trips
                                .iter()
                                .map(|&t| p.trips[t as usize].times.at(pos, departure)),
                        );
                    }
                }
            }
        }
        Self {
            values: values.into_boxed_slice(),
            departure_at,
        }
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
