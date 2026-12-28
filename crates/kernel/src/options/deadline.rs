//! Latest feasible departure under a FIFO model with waiting allowed.
//!
//! The start is at most one trip budget before the deadline. The feasible
//! seconds in this interval form a prefix. A traveler at any earlier second
//! can take the same vehicles without exceeding the budget. A separate cap
//! on waiting or a non-FIFO source would invalidate this proof.

/// A reverse scan predicts the last departure. A forward witness and
/// a failed probe one second later prove the boundary. An incorrect
/// prediction only narrows the interval where refinement must continue.
pub(crate) fn latest<T>(
    start: i32,
    deadline: i32,
    hint: Option<i32>,
    mut probe: impl FnMut(i32) -> Result<Option<T>, crate::RouteError>,
    arrival: impl Fn(&T) -> i32,
) -> Result<Option<T>, crate::RouteError> {
    let (low, high, first) = if let Some(d) = hint.filter(|d| (start..=deadline).contains(d)) {
        // Check the successor first. When the prediction is exact the
        // final search arena then holds the winning path, including every
        // transfer whose street cost the forward solver had to verify.
        let later = if d < deadline { probe(d + 1)? } else { None };
        if let Some(trip) = later {
            (d + 1, deadline, Some(trip))
        } else if let Some(trip) = probe(d)? {
            return Ok(Some(trip));
        } else if d == start {
            return Ok(None);
        } else {
            (start, d - 1, probe(start)?)
        }
    } else {
        (start, deadline, probe(start)?)
    };
    let Some(first) = first else {
        return Ok(None);
    };
    let offset = deadline - arrival(&first);
    let (_, best) = refine(low, high, first, offset, probe)?;
    Ok(Some(best))
}

/// Retain the best actual itinerary. Check the predicted cutoff and its
/// successor, then bisect any unresolved interval. Never shift leg times.
fn refine<T>(
    mut low: i32,
    deadline: i32,
    mut best: T,
    offset: i32,
    mut probe: impl FnMut(i32) -> Result<Option<T>, crate::RouteError>,
) -> Result<(i32, T), crate::RouteError> {
    let mut high = deadline;
    let guess = low + offset.clamp(0, high - low);
    let mut hints = [guess, guess + 1].into_iter();
    while low < high {
        let d = hints
            .find(|&d| low < d && d <= high)
            .unwrap_or(low + (high - low + 1) / 2);
        if let Some(trip) = probe(d)? {
            low = d;
            best = trip;
        } else {
            high = d - 1;
        }
    }
    Ok((low, best))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forward_witness_recovers_every_early_and_late_prediction() {
        for last in 99..=150 {
            for hint in (99..=151).map(Some).chain([None]) {
                let mut probes = Vec::new();
                let result = latest(
                    100,
                    150,
                    hint,
                    |d| {
                        assert!((100..=150).contains(&d));
                        assert!(!probes.contains(&d));
                        probes.push(d);
                        Ok((d <= last).then_some((d, d + 150 - last)))
                    },
                    |trip| trip.1,
                )
                .unwrap();
                assert_eq!(result, (last >= 100).then_some((last, 150)));
                if hint == Some(last) && (100..150).contains(&last) {
                    assert_eq!(probes, [last + 1, last]);
                }
            }
        }
    }

    #[test]
    fn direct_walk_checks_arrival_slack_and_its_successor() {
        let deadline = 1_123;
        let walk = 103;
        let low = 1_003;
        let mut probes = vec![];
        let found = refine(low, deadline, low + walk, deadline - low - walk, |d| {
            probes.push(d);
            Ok((d + walk <= deadline).then_some(d + walk))
        });
        assert_eq!(found, Ok((1_020, deadline)));
        assert_eq!(probes, [1_020, 1_021]);
    }

    #[test]
    fn wrong_estimates_still_recover_every_cutoff_and_its_witness() {
        for offset in 0..60 {
            for hint in -1..=60 {
                let last = 1_003 + offset;
                let mut probes = 0;
                let found = refine(1_003, 1_063, 1_003, hint, |d| {
                    probes += 1;
                    Ok((d <= last).then_some(d))
                });
                assert_eq!(found, Ok((last, last)));
                assert!(probes <= 8);
            }
        }
        assert_eq!(refine(61, 61, (), 0, |_| unreachable!()), Ok((61, ())));
        assert!(refine(1, 61, (), 3, |_| Err(crate::RouteError::Cancelled)).is_err());
    }
}
