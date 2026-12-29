//! Bounded alternatives for scheduled transit. Only these calls keep
//! distinct incoming routes at equal times. Compare the existing label
//! chains in reverse order without copying signatures into every label.
use super::{Arrival, Label, Step, NONE};
use crate::{OptionGrouping, RouteError, TransitLayer, TripOptionsParams};

#[derive(Clone, Copy)]
pub(crate) struct Margin {
    seconds: u32,
    pub(super) max_labels: u32,
}

impl Margin {
    pub(crate) fn for_options(
        p: &TripOptionsParams,
        layer: Option<&TransitLayer>,
        criteria: super::Criteria,
    ) -> Result<Option<Self>, RouteError> {
        let OptionGrouping::RoutesWithin {
            seconds,
            max_labels,
        } = p.grouping
        else {
            return Ok(None);
        };
        if max_labels == 0 {
            return Err(RouteError::Invalid("max_labels must be positive".into()));
        }
        let time_only = super::Criteria {
            time: true,
            ..Default::default()
        };
        if p.transit_modes.is_empty()
            || p.fare_structure.is_some()
            || criteria != time_only
            || layer.is_some_and(|l| l.has_frequencies() || l.has_transfer_constraints())
        {
            return Err(RouteError::Invalid(
                "RoutesWithin requires time-only scheduled transit without fares, frequency periods, transfer minima or prohibitions".into(),
            ));
        }
        Ok(Some(Self {
            seconds,
            max_labels,
        }))
    }

    /// The caller already checked that a is no later and uses no more
    /// boardings. Within the margin, different routes can still matter
    /// after a common transfer or ride.
    pub(super) fn dominates(
        self,
        a: &Label,
        b: &Label,
        arena: &[Label],
        layer: &TransitLayer,
        prefer_less_walking: bool,
    ) -> bool {
        // Walking can decide which representative survives within a
        // route. It must never admit a path outside the stop margin.
        a.rides < b.rides
            || a.time.abs_diff(b.time) > self.seconds
            || ((!prefer_less_walking || a.walk <= b.walk) && same_routes(a, b, arena, layer))
    }

    /// Once the passenger has reached the door no further boarding is
    /// possible. Compare elapsed times, including the last walk, across
    /// different egress stops regardless of the number of rides.
    pub(super) fn beaten(self, best: Option<i32>, total: i64) -> bool {
        best.is_some_and(|t| i64::from(t) + i64::from(self.seconds) < total)
    }

    pub(super) fn record(self, dest: &mut super::Dest, candidate: Arrival) {
        if self.beaten(dest.best, candidate.total.into()) {
            return;
        }
        dest.best = Some(
            dest.best
                .map_or(candidate.total, |t| t.min(candidate.total)),
        );
        // A later discovery can tighten the margin. Filter once when
        // the search ends, avoiding a rescan of all tied journeys here.
        dest.trips.push(candidate);
    }
}

pub(super) fn same_routes(a: &Label, b: &Label, arena: &[Label], layer: &TransitLayer) -> bool {
    fn preceding<'a>(mut l: &'a Label, arena: &'a [Label]) -> Option<(u32, &'a Label)> {
        loop {
            let previous = match l.back {
                NONE => return None,
                id => &arena[id as usize],
            };
            if let Step::Ride { pattern, .. } = l.step {
                return Some((pattern, previous));
            }
            l = previous;
        }
    }
    let (mut a, mut b) = (a, b);
    loop {
        match (preceding(a, arena), preceding(b, arena)) {
            (None, None) => return true,
            (Some((p, x)), Some((q, y)))
                if layer.pattern_route[p as usize] == layer.pattern_route[q as usize] =>
            {
                if std::ptr::eq(x, y) {
                    return true;
                }
                a = x;
                b = y;
            }
            _ => return false,
        }
    }
}
