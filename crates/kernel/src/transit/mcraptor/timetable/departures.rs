//! Find the first eligible active trip in pattern order.
//!
//! The first departure past a threshold can precede a faster vehicle.
//! Preserve that choice even when trips overtake, run late or tie.

use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError};

/// Consecutive active trips per bound. A smaller group reduces the
/// final scan at the cost of more clocks per simultaneous request.
const GROUP: usize = 4;

/// One running maximum per stop through each complete group before the
/// last. The final group needs no bound. It may have fewer than GROUP
/// trips. A pattern with only one group needs no allocation.
pub(super) struct Departures {
    through: Box<[i32]>,
}

impl Departures {
    /// Each active trip supplies exactly one departure per position.
    pub(super) fn new<'a, T>(
        trips: &'a [T],
        stops: usize,
        times: impl Fn(&'a T) -> &'a [i32],
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        cancel.check()?;
        let groups = trips.len().saturating_sub(1) / GROUP;
        let too_large = || RouteError::Invalid("fare timetable exceeds available memory".into());
        let count = groups.checked_mul(stops).ok_or_else(too_large)?;
        let mut through = Vec::new();
        through.try_reserve_exact(count).map_err(|_| too_large())?;
        for (i, group) in trips.chunks_exact(GROUP).take(groups).enumerate() {
            cancel.check_every(i, RECORDS_PER_CHECK / GROUP)?;
            let start = through.len();
            let first = times(&group[0]);
            debug_assert_eq!(first.len(), stops);
            for chunk in first.chunks(RECORDS_PER_CHECK) {
                if chunk.len() == RECORDS_PER_CHECK {
                    cancel.check()?;
                }
                through.extend_from_slice(chunk);
            }
            let (before, current) = through.split_at_mut(start);
            if start > 0 {
                include(current, &before[start - stops..], cancel)?;
            }
            for trip in &group[1..] {
                include(current, times(trip), cancel)?;
            }
        }
        cancel.check()?;
        Ok(Self {
            through: through.into_boxed_slice(),
        })
    }

    /// The bounds at a fixed position never decrease. Everything before
    /// the first group with a bound strictly above the threshold is too
    /// early. If none qualifies, only the last group can still work.
    #[inline]
    pub(super) fn first_later<T>(
        &self,
        trips: &[T],
        stops: usize,
        pos: usize,
        earliest: i32,
        hint: usize,
        at: impl Fn(&T) -> i32,
    ) -> Option<(usize, i32)> {
        let last = trips.len().saturating_sub(1) / GROUP;
        debug_assert_eq!(self.through.len(), last * stops);
        let start = self.group(last, stops, pos, earliest, hint / GROUP) * GROUP;
        let end = (start + GROUP).min(trips.len());
        trips[start..end].iter().enumerate().find_map(|(i, trip)| {
            let time = at(trip);
            (time > earliest).then_some((start + i, time))
        })
    }

    /// Probe the last successful boarding first. It can only guide the
    /// search. Recheck both boundaries at this stop for the new threshold.
    #[inline]
    fn group(&self, last: usize, stops: usize, pos: usize, earliest: i32, hint: usize) -> usize {
        debug_assert!(hint <= last);
        let too_early = |g: usize| self.through[g * stops + pos] <= earliest;
        let (mut left, mut right) = if hint > 0 && !too_early(hint - 1) {
            (0, hint - 1)
        } else if hint < last && too_early(hint) {
            (hint + 1, last)
        } else {
            return hint;
        };
        // Finish a short interval in order. Even fully reversed trips
        // require only a logarithmic number of bounds and one group.
        while right - left > GROUP {
            let mid = (left + right) / 2;
            if too_early(mid) {
                left = mid + 1;
            } else {
                right = mid;
            }
        }
        while left < right && too_early(left) {
            left += 1;
        }
        left
    }
}

/// Reduce one clock column into the current group's bounds.
fn include(latest: &mut [i32], clocks: &[i32], cancel: &CancelToken) -> Result<(), RouteError> {
    debug_assert_eq!(latest.len(), clocks.len());
    let blocks = latest
        .chunks_mut(RECORDS_PER_CHECK)
        .zip(clocks.chunks(RECORDS_PER_CHECK));
    for (dst, src) in blocks {
        if dst.len() == RECORDS_PER_CHECK {
            cancel.check()?;
        }
        for (max, &time) in dst.iter_mut().zip(src) {
            *max = (*max).max(time);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
