//! Fixed-order visits. A stopover ends a journey. An interchange within
//! an ongoing journey belongs to the transit search and its transfer rules.
use crate::{Candidate, Coordinate, Engine, RouteRequest, location};
use serde::{Deserialize, Serialize};

/// An independent activity on the same service clock.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    /// Location visited in the supplied order.
    pub point: Coordinate,
    /// Uninterrupted duration. Zero allows an immediate change of journey.
    #[serde(default)]
    pub stay_s: u32,
    /// Earliest allowed start since midnight, inclusive.
    #[serde(default)]
    pub start_from_s: u32,
    /// Latest allowed start since midnight, inclusive.
    pub start_by_s: Option<u32>,
}

impl Visit {
    fn latest(&self, end: u32) -> u32 {
        self.start_by_s
            .unwrap_or(end - 1)
            .min((end - 1).saturating_sub(self.stay_s))
    }

    fn validate(&self, end: u32) -> Result<(), String> {
        location(&self.point)?;
        if self.stay_s >= end
            || self.start_by_s.is_some_and(|s| s >= end)
            || self.start_from_s > self.latest(end)
        {
            return Err("invalid visit window or stay outside the service day".into());
        }
        Ok(())
    }
}

/// Search the supplied sequence, preserving visit order and durations.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViaRequest {
    /// First origin, last destination and shared per-journey limits.
    pub query: RouteRequest,
    /// Between one and 32 ordered intermediate visits.
    pub visits: Vec<Visit>,
    /// Optional direct walking ceiling for the first and last journey only.
    pub endpoint_walk_s: Option<u32>,
}

/// Actual visit times in local seconds. A gap before or after a stay is
/// time spent waiting at the visit, separate from transit waiting time.
#[derive(Debug, Serialize)]
pub struct VisitTimes {
    pub arrival_s: u32,
    pub start_s: u32,
    pub end_s: u32,
    pub departure_s: u32,
}

/// A chronological chain of independent journeys and visits.
#[derive(Debug, Serialize)]
pub struct Chain {
    pub departure_s: u32,
    pub arrival_s: u32,
    pub estimated: bool,
    pub segments: Vec<Candidate>,
    pub visits: Vec<VisitTimes>,
}

impl Engine {
    /// Depart at the specified time and start each visit as soon as possible,
    /// or work back from a deadline with the latest allowed starts.
    /// No discretionary departure shifts, permutations or shortened visits.
    /// Returns None when this policy cannot connect the chain.
    pub fn via(&self, q: &ViaRequest) -> Result<Option<Chain>, String> {
        self.via_with_cancel(q, &crate::CancelToken::new())
    }

    /// As [via](Self::via), with one stop signal shared by every segment.
    pub fn via_with_cancel(
        &self,
        q: &ViaRequest,
        cancel: &crate::CancelToken,
    ) -> Result<Option<Chain>, String> {
        crate::checkpoint(cancel)?;
        let n = q.visits.len();
        if !(1..=32).contains(&n) {
            return Err("expected 1..32 visits".into());
        }
        let clock_end = q.query.limits.clock_end();
        for v in &q.visits {
            v.validate(clock_end)?;
        }
        location(&q.query.origin)?;
        location(&q.query.destination)?;
        let mut segment = q.query.clone();
        let back = segment.arrive_by;
        let mut segments = Vec::with_capacity(n + 1);
        let mut starts = vec![0; n];
        for k in 0..=n {
            let i = if back { n - k } else { k };
            segment.origin = if i == 0 {
                q.query.origin
            } else {
                q.visits[i - 1].point
            };
            segment.destination = if i == n {
                q.query.destination
            } else {
                q.visits[i].point
            };
            let direct = q.query.policy.direct_walk_s;
            segment.policy.direct_walk_s = if i == 0 || i == n {
                q.endpoint_walk_s.or(direct)
            } else {
                direct
            };
            let Some(result) = self.route_with_cancel(&segment, cancel)? else {
                return Ok(None);
            };
            if back && i > 0 {
                let v = &q.visits[i - 1];
                let Some(t) = result.departure_s.checked_sub(v.stay_s) else {
                    return Ok(None);
                };
                let start = t.min(v.latest(clock_end));
                if start < v.start_from_s {
                    return Ok(None);
                }
                starts[i - 1] = start;
                segment.at_s = start;
            } else if !back && i < n {
                let v = &q.visits[i];
                let start = result.arrival_s.max(v.start_from_s);
                if start > v.latest(clock_end) {
                    return Ok(None);
                }
                starts[i] = start;
                segment.at_s = start + v.stay_s;
            }
            segments.push(result);
        }
        if back {
            segments.reverse();
        }
        let mut visits = Vec::with_capacity(n);
        for (i, (v, start_s)) in q.visits.iter().zip(starts).enumerate() {
            let arrival_s = segments[i].arrival_s;
            let end_s = start_s + v.stay_s;
            let departure_s = segments[i + 1].departure_s;
            if arrival_s > start_s
                || end_s > departure_s
                || !(v.start_from_s..=v.latest(clock_end)).contains(&start_s)
            {
                return Err("inconsistent visit reconstruction".into());
            }
            visits.push(VisitTimes {
                arrival_s,
                start_s,
                end_s,
                departure_s,
            });
        }
        Ok(Some(Chain {
            departure_s: segments[0].departure_s,
            arrival_s: segments[n].arrival_s,
            estimated: segments.iter().any(|r| r.estimated),
            segments,
            visits,
        }))
    }
}
