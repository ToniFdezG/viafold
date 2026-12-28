//! Invert the same period clocks as `frequency::Boarding`. A later
//! alighting permits a larger start offset on the *same* template.
//! No list of departures, samples or passenger times is materialized.
use super::{CancelToken, Pattern, PatternRun, Round, RouteError, TimingPolicy, UNREACHED};
use crate::gtfs::jparse::INT_MISSING;
use crate::transit::layer::FrequencyEntry;

/// Maximum readiness relative to the template. The half interval uses
/// the last excluded second when there is a positive boarding margin.
#[derive(Clone, Copy)]
enum Limit {
    Ready(i64),
    Half(i64),
}

fn invert(f: &FrequencyEntry, until: i64, timing: TimingPolicy) -> Option<Limit> {
    if f.start == INT_MISSING || f.end == INT_MISSING || f.headway <= 0 {
        return None;
    }
    let start = i64::from(f.start);
    let end = i64::from(f.end);
    let h = i64::from(f.headway);
    if f.exact {
        let cap = until.min(end - 1);
        (cap >= start).then(|| Limit::Ready(start + (cap - start) / h * h))
    } else if !timing.allow_estimates {
        None
    } else if timing.full_headway {
        let cap = until.min(end - 1);
        (cap >= start).then_some(Limit::Ready(cap - h))
    } else {
        // The expected half-wait convention permits boarding at the end.
        let cap = until.min(end) - h / 2;
        (cap >= start).then_some(Limit::Half(cap))
    }
}

/// Most requests need one scratch row. Keep the unadjusted half waits
/// separate only when first and subsequent boarding margins differ in
/// whether they are positive. Reuse this allocation for the next round.
#[derive(Default)]
pub(super) struct HalfWaits(Vec<i32>);

impl HalfWaits {
    pub(super) fn clear(&mut self) {
        self.0.fill(UNREACHED);
    }

    pub(super) fn finish<'a>(
        &'a mut self,
        first: &'a mut [i32],
        timing: TimingPolicy,
    ) -> (&'a [i32], &'a [i32]) {
        if self.0.is_empty() {
            return (first, first);
        }
        for (f, h) in first.iter_mut().zip(&mut self.0) {
            let regular = *f;
            let half = *h;
            let bound = |margin: u16| {
                regular.max(half.saturating_add(i32::from(margin > 0 && half != UNREACHED)))
            };
            *f = bound(timing.board_slack_s);
            *h = bound(timing.transfer_slack_s);
        }
        (first, &self.0)
    }
}

impl Round<'_> {
    pub(super) fn frequency(
        &mut self,
        pattern: &Pattern,
        run: &PatternRun,
        cancel: &CancelToken,
        half: &mut HalfWaits,
    ) -> Result<(), RouteError> {
        let timing = self.timing;
        let allow = timing.allow_estimates;
        if !allow && !run.any_exact_period {
            return Ok(());
        }
        let positive = timing.board_slack_s > 0;
        let mixed = positive != (timing.transfer_slack_s > 0);
        let candidates =
            run.periods
                .candidates(&run.freq, self.start, self.deadline.saturating_add(1));
        let mut work = 0usize;
        for &id in candidates {
            let t = &pattern.trips[id as usize];
            let mut until = i64::MIN;
            let mut ready = i64::MIN;
            let mut expected = i64::MIN;
            for (j, &s) in pattern.stops.iter().enumerate().rev() {
                if work.is_multiple_of(1024) {
                    cancel.check()?;
                }
                work += 1;
                let s = s as usize;
                // Use downstream calls only, including on loops.
                if until != i64::MIN && pattern.pickups[j] && (allow || t.published(j, true)) {
                    let dep = i64::from(t.clock(j, true, timing.equal_stops));
                    let clock = |offset: i64| {
                        offset
                            .saturating_add(dep)
                            .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                            as i32
                    };
                    self.board[s] = self.board[s].max(clock(ready));
                    if expected != i64::MIN {
                        if mixed {
                            if half.0.is_empty() {
                                half.0.resize(self.board.len(), UNREACHED);
                            }
                            half.0[s] = half.0[s].max(clock(expected));
                        } else {
                            self.board[s] =
                                self.board[s].max(clock(expected + i64::from(positive)));
                        }
                    }
                }
                if j == 0
                    || !pattern.dropoffs[j]
                    || self.latest[s] < self.start
                    || (!allow && !t.published(j, false))
                {
                    continue;
                }
                let bound =
                    i64::from(self.latest[s]) - i64::from(t.clock(j, false, timing.equal_stops));
                if bound <= until {
                    continue;
                }
                until = bound;
                // Offsets do not depend on the pickup stop. Only a
                // better downstream bound can admit a later service.
                for f in &t.frequencies {
                    if work.is_multiple_of(1024) {
                        cancel.check()?;
                    }
                    work += 1;
                    match invert(f, until, timing) {
                        Some(Limit::Ready(v)) => ready = ready.max(v),
                        Some(Limit::Half(v)) => expected = expected.max(v),
                        None => {}
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::search::frequency::Boarding;

    #[test]
    fn inverse_matches_each_forward_second_including_both_period_limits() {
        for exact in [false, true] {
            for full_headway in [false, true] {
                for headway in [1, 2, 5, 12] {
                    let f = FrequencyEntry {
                        start: 12,
                        end: 22,
                        headway,
                        exact,
                    };
                    for slack in [0, 1, 6] {
                        let timing = TimingPolicy {
                            allow_estimates: true,
                            full_headway,
                            ..Default::default()
                        };
                        for offset in [0, 9] {
                            for limit in 0..=35 {
                                let last =
                                    invert(&f, i64::from(limit - offset), timing).map(|bound| {
                                        let ready = match bound {
                                            Limit::Ready(x) => x,
                                            Limit::Half(x) => x + i64::from(slack > 0),
                                        };
                                        ready + i64::from(offset - slack)
                                    });
                                for time in 0..=35 {
                                    let forward =
                                        Boarding::new(time + slack - 1, time, full_headway);
                                    let fits = forward.at(&f, offset).is_some_and(|t| t <= limit);
                                    assert_eq!(
                                        fits,
                                        last.is_some_and(|t| i64::from(time) <= t),
                                        "t={time} limit={limit} offset={offset} h={headway} slack={slack} exact={exact} full={full_headway}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn strict_and_malformed_periods_never_supply_an_estimate() {
        let f = FrequencyEntry {
            start: 10,
            end: 20,
            headway: 3,
            exact: false,
        };
        let strict = TimingPolicy {
            allow_estimates: false,
            ..Default::default()
        };
        assert!(invert(&f, i64::MAX, strict).is_none());
        for invalid in [
            FrequencyEntry {
                start: INT_MISSING,
                ..f
            },
            FrequencyEntry {
                end: INT_MISSING,
                ..f
            },
            FrequencyEntry { headway: 0, ..f },
            FrequencyEntry { headway: -1, ..f },
        ] {
            assert!(invert(
                &invalid,
                i64::MAX,
                TimingPolicy {
                    allow_estimates: true,
                    ..strict
                }
            )
            .is_none());
        }
    }
}
