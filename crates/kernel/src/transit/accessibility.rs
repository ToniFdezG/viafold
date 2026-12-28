// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Accessibility to opportunities (`accessibility()`): for each
//! origin, the sum over destinations of `opportunities * weight(t)`, where
//! `t` is a travel-time percentile in seconds and `weight` a decay function
//! of `t` and a cutoff (R5 `TravelTimeReducer.recordTravelTimePercentilesForTarget`,
//! `AccessibilityResult`, and the ported `AccessibilityEstimator`).
//!
//! Travel times come from the same computation as the travel-time
//! matrices: [`super::matrix`] for walk + transit and
//! [`crate::street::router`] for street-only modes. Unlike the matrices,
//! nothing is rounded to minutes: the decay is applied to the percentile in
//! whole seconds (`TravelTimeReducer.java:217-226`), and the sum is the
//! raw double, unrounded.

use super::decay::{Decay, DecayFunction};
use super::matrix::{
    check_percentiles, percentile_index, rows, Query, TransitBatch, TransitData, TransitParams,
};
use super::raptor::UNREACHED;
use super::TransitLayer;
use crate::street::router::{travel_time_seconds, Mode, RouteParams};
use crate::street::StreetNetwork;
use crate::RouteError;

/// `AnalysisWorkerTask.MAX_REGIONAL_CUTOFFS`.
const MAX_CUTOFFS: usize = 12;

/// How to weight the opportunities; the defaults are `cutoffs = 30` and
/// `decay_function = "step"`). Fill it in by changing the fields of
/// [`AccessibilityParams::default()`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AccessibilityParams {
    /// Cutoffs in whole minutes: 1 to 12 values in 0..=120, in any order
    /// (they are sorted ascending). Pass the single placeholder `0` with
    /// [`DecayFunction::FixedExponential`], which ignores it.
    pub cutoffs: Vec<i32>,
    /// The decay function and its parameter.
    pub decay: DecayFunction,
}

impl Default for AccessibilityParams {
    fn default() -> Self {
        AccessibilityParams {
            cutoffs: vec![30],
            decay: DecayFunction::Step,
        }
    }
}

/// Accessibility per origin, opportunity column, percentile and cutoff:
/// the raw double, unrounded.
///
/// The values are held in one buffer, origin by origin, then opportunity
/// column, percentile and cutoff (the cutoff varies fastest), which
/// [`into_values`](Accessibility::into_values) hands over without copying.
#[derive(Debug, Clone, PartialEq)]
pub struct Accessibility {
    /// Percentiles in output order (ascending).
    percentiles: Vec<i32>,
    /// Cutoffs in minutes, in output order (ascending).
    cutoffs: Vec<i32>,
    n_opportunities: usize,
    /// `[origin][opportunity][percentile][cutoff]`, flattened.
    values: Vec<f64>,
}

impl Accessibility {
    /// Number of origins.
    pub fn n_origins(&self) -> usize {
        match self.per_origin() {
            0 => 0,
            per => self.values.len() / per,
        }
    }

    /// Number of opportunity columns, in the order of the destinations'
    /// columns (see [`Destinations::new`]).
    pub fn n_opportunities(&self) -> usize {
        self.n_opportunities
    }

    /// The percentiles, in output order (ascending).
    pub fn percentiles(&self) -> &[i32] {
        &self.percentiles
    }

    /// The cutoffs in minutes, in output order (ascending). With
    /// [`DecayFunction::FixedExponential`], which ignores cutoffs, whatever
    /// [`AccessibilityParams::cutoffs`] held (usually the placeholder
    /// `0`).
    pub fn cutoffs(&self) -> &[i32] {
        &self.cutoffs
    }

    /// Values per origin: opportunity columns x percentiles x cutoffs.
    pub fn per_origin(&self) -> usize {
        self.n_opportunities * self.percentiles.len() * self.cutoffs.len()
    }

    /// Accessibility of `origin` to opportunity column `opportunity` at the
    /// `percentile`-th percentile and `cutoff`-th cutoff (indices into
    /// [`percentiles`](Accessibility::percentiles) and
    /// [`cutoffs`](Accessibility::cutoffs)). Panics when an index is out of
    /// range.
    pub fn get(&self, origin: usize, opportunity: usize, percentile: usize, cutoff: usize) -> f64 {
        let (np, nc) = (self.percentiles.len(), self.cutoffs.len());
        assert!(
            origin < self.n_origins()
                && opportunity < self.n_opportunities
                && percentile < np
                && cutoff < nc,
            "({origin}, {opportunity}, {percentile}, {cutoff}) is out of range"
        );
        self.values[origin * self.per_origin() + (opportunity * np + percentile) * nc + cutoff]
    }

    /// Every value, origin by origin, then opportunity column, percentile
    /// and cutoff (the cutoff varies fastest).
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Every value, in the order of [`values`](Accessibility::values),
    /// without copying.
    pub fn into_values(self) -> Vec<f64> {
        self.values
    }
}

/// Destination points with their opportunity counts: `opportunities[k][j]`
/// is the count of opportunity kind `k` at `points[j]` (one column per
/// `opportunities_colnames` entry of the packages). Made with
/// [`Destinations::new`].
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Destinations<'a> {
    /// `(lat, lon)` degrees.
    pub points: &'a [(f64, f64)],
    /// One column per kind of opportunity, one count per point.
    pub opportunities: &'a [Vec<f64>],
}

impl<'a> Destinations<'a> {
    /// Destination `points` (`(lat, lon)` degrees) and their opportunity
    /// counts, one column per kind of opportunity with one count per
    /// point. The accessibility functions check that every column has one
    /// count per point.
    pub fn new(points: &'a [(f64, f64)], opportunities: &'a [Vec<f64>]) -> Self {
        Destinations {
            points,
            opportunities,
        }
    }
}

/// The validated request: decay, cutoffs in seconds with their zero points,
/// percentiles and opportunity counts (R5 `TravelTimeReducer` constructor).
struct Reducer<'a> {
    decay: Decay,
    percentiles: Vec<i32>,
    cutoffs_minutes: Vec<i32>,
    cutoffs_seconds: Vec<i32>,
    zero_points: Vec<i32>,
    /// Borrow the original columns. Both the positive-count mask
    /// and the accumulator ignore missing (NaN) values.
    opportunities: &'a [Vec<f64>],
    /// Destinations where some opportunity count is positive; the others
    /// cannot change any sum.
    useful: Vec<bool>,
}

impl<'a> Reducer<'a> {
    fn new(
        percentiles: &[i32],
        a: &AccessibilityParams,
        opportunities: &'a [Vec<f64>],
        n_destinations: usize,
    ) -> Result<Self, String> {
        // AnalysisWorkerTask.validatePercentiles (sorted first)
        check_percentiles(percentiles)?;
        let mut percentiles = percentiles.to_vec();
        percentiles.sort_unstable();
        // AnalysisWorkerTask.validateCutoffsMinutes (sorted first)
        let mut cutoffs = a.cutoffs.clone();
        cutoffs.sort_unstable();
        if cutoffs.is_empty() || cutoffs.len() > MAX_CUTOFFS {
            return Err(format!(
                "between 1 and {MAX_CUTOFFS} cutoffs are allowed, got {}",
                cutoffs.len()
            ));
        }
        if let Some(c) = cutoffs.iter().find(|c| !(0..=120).contains(*c)) {
            return Err(format!("cutoffs must be 0 to 120 minutes, got {c}"));
        }
        if opportunities.is_empty() {
            return Err("at least one opportunity column is required".into());
        }
        for (k, col) in opportunities.iter().enumerate() {
            if col.len() != n_destinations {
                return Err(format!(
                    "opportunity column {k} has {} values for {n_destinations} destinations",
                    col.len()
                ));
            }
            if let Some(v) = col.iter().find(|v| v.is_infinite()) {
                return Err(format!(
                    "opportunity column {k} has a non-finite value ({v})"
                ));
            }
        }
        let decay = Decay::new(a.decay.clone())?;
        let cutoffs_seconds: Vec<i32> = cutoffs.iter().map(|c| c * 60).collect();
        let zero_points = cutoffs_seconds
            .iter()
            .map(|&c| decay.reaches_zero_at(c))
            .collect();
        let useful = (0..n_destinations)
            .map(|j| opportunities.iter().any(|c| c[j] > 0.0))
            .collect();
        Ok(Reducer {
            decay,
            percentiles,
            cutoffs_minutes: cutoffs,
            cutoffs_seconds,
            zero_points,
            opportunities,
            useful,
        })
    }

    fn per_origin(&self) -> usize {
        self.opportunities.len() * self.percentiles.len() * self.cutoffs_seconds.len()
    }

    /// `TravelTimeReducer.extractTravelTimePercentilesAndRecord` for one
    /// target: sort the per-iteration seconds, take the percentiles, add the
    /// weighted opportunities into `acc` (`[opportunity][percentile][cutoff]`).
    fn record(&self, target: usize, times: &mut [i32], pct: &mut Vec<i32>, acc: &mut [f64]) {
        if !self.useful[target] {
            return;
        }
        times.sort_unstable();
        let n = times.len();
        pct.clear();
        pct.extend(
            self.percentiles
                .iter()
                .map(|&p| times[percentile_index(p, n).min(n - 1)]),
        );
        let (np, nc) = (self.percentiles.len(), self.cutoffs_seconds.len());
        // TravelTimeReducer.java:250-279
        for k in 0..self.opportunities.len() {
            let count = self.opportunities[k][target];
            // `if (!(opportunityCountAtTarget > 0)) continue;`
            if count.is_nan() || count <= 0.0 {
                continue;
            }
            for (p, &t) in pct.iter().enumerate() {
                if t == UNREACHED {
                    // percentiles are ascending: the rest are UNREACHED too
                    break;
                }
                // backward through the cutoffs, stopping at the first whose
                // zero point the time reaches
                for c in (0..nc).rev() {
                    if t >= self.zero_points[c] {
                        break;
                    }
                    let w = self.decay.weight(self.cutoffs_seconds[c], t);
                    if w > 0.0 {
                        acc[(k * np + p) * nc + c] += count * w;
                    }
                }
            }
        }
    }

    fn finish(self, n_origins: usize, values: Vec<f64>) -> Accessibility {
        debug_assert_eq!(values.len(), n_origins * self.per_origin());
        Accessibility {
            n_opportunities: self.opportunities.len(),
            percentiles: self.percentiles,
            cutoffs: self.cutoffs_minutes,
            values,
        }
    }
}

/// The work of [`crate::transit_accessibility`].
pub(crate) fn transit_accessibility(
    net: &StreetNetwork,
    layer: &TransitLayer,
    data: &TransitData,
    origins: &[(f64, f64)],
    destinations: &Destinations,
    p: &TransitParams,
    a: &AccessibilityParams,
) -> Result<Accessibility, RouteError> {
    let r = Reducer::new(
        &p.percentiles,
        a,
        destinations.opportunities,
        destinations.points.len(),
    )
    .map_err(RouteError::Invalid)?;
    let q = Query::new(net, layer, data, destinations.points, p)?;
    TransitBatch::single(q, origins).scores(0..origins.len(), r)
}

impl TransitBatch<'_> {
    /// Sum opportunities for one independent departure window and a
    /// half-open range of origins. Each weight column follows the original
    /// destination order. Apply decay to seconds before any rounding.
    pub fn accessibility(
        &mut self,
        departure_s: i32,
        origins: std::ops::Range<usize>,
        opportunities: &[Vec<f64>],
        a: &AccessibilityParams,
    ) -> Result<Accessibility, RouteError> {
        let r = Reducer::new(
            &self.params().percentiles,
            a,
            opportunities,
            self.destinations(),
        )
        .map_err(RouteError::Invalid)?;
        self.select(departure_s, &origins)?;
        self.scores(origins, r)
    }

    fn scores(
        &self,
        origins: std::ops::Range<usize>,
        r: Reducer<'_>,
    ) -> Result<Accessibility, RouteError> {
        let values = rows::fill(
            self.params(),
            origins.len(),
            r.per_origin(),
            0.0,
            |i, scratch, acc| {
                let mut pct = Vec::with_capacity(r.percentiles.len());
                self.route(origins.start + i, scratch, |j, times| {
                    r.record(j, times, &mut pct, acc)
                })?;
                Ok(())
            },
        )?;
        Ok(r.finish(origins.len(), values))
    }
}

/// The work of [`crate::street_accessibility`].
pub(crate) fn street_accessibility(
    net: &StreetNetwork,
    origins: &[(f64, f64)],
    destinations: &Destinations,
    mode: Mode,
    params: &RouteParams,
    percentiles: &[i32],
    a: &AccessibilityParams,
) -> Result<Accessibility, RouteError> {
    let r = Reducer::new(
        percentiles,
        a,
        destinations.opportunities,
        destinations.points.len(),
    )
    .map_err(RouteError::Invalid)?;
    let per = r.per_origin();
    let rows = travel_time_seconds(
        net,
        origins,
        destinations.points,
        mode,
        params,
        |_, times| {
            let mut acc = vec![0.0; per];
            if let Some(times) = times {
                let mut pct = Vec::with_capacity(r.percentiles.len());
                let mut one = [0i32];
                for (j, &t) in times.iter().enumerate() {
                    one[0] = t;
                    r.record(j, &mut one, &mut pct, &mut acc);
                }
            }
            acc
        },
    )?;
    Ok(r.finish(origins.len(), rows.concat()))
}

/// The trip limits of `accessibility()`, derived from what the user asked.
/// Given the user's `max_trip_duration` and `max_walk_time` (`None` = `Inf`)
/// in minutes, returns the `(max_trip_duration, max_walk_time)` to route
/// with:
/// - `max_trip_duration` may not be below the largest cutoff (an error);
/// - with the `step` function it becomes the largest cutoff;
/// - `max_walk_time = Inf` then becomes that `max_trip_duration`;
/// - for walking alone (`walk_only`, no transit) `max_trip_duration` is
///   reduced to `max_walk_time`. (Bicycle and car alone have their own
///   limits, which also default to `max_trip_duration`.)
pub fn accessibility_trip_limits(
    decay: &DecayFunction,
    cutoffs: Option<&[i32]>,
    max_trip_duration: i32,
    max_walk_time: Option<i32>,
    walk_only: bool,
) -> Result<(i32, i32), RouteError> {
    if max_trip_duration < 1 {
        return Err(RouteError::Invalid(format!(
            "max_trip_duration must be at least 1, got {max_trip_duration}"
        )));
    }
    let mut m = max_trip_duration;
    if let Some(cutoffs) = cutoffs {
        let top = cutoffs.iter().copied().max().unwrap_or(0);
        if m < top {
            return Err(RouteError::Invalid(
                "'max_trip_duration' cannot be shorter than 'max(cutoffs)'".into(),
            ));
        }
        if *decay == DecayFunction::Step {
            m = top;
        }
    }
    let w = match max_walk_time {
        Some(w) if w >= 1 => w,
        Some(w) => {
            return Err(RouteError::Invalid(format!(
                "max_walk_time must be at least 1, got {w}"
            )))
        }
        None => m,
    };
    if walk_only && w < m {
        m = w;
    }
    Ok((m, w))
}
