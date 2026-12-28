//! Aggregate at full second resolution in the search layer. This avoids
//! sending an entire matrix to the caller for each opportunity column.
use crate::matrix::Prepared;
use crate::{Engine, MatrixRequest, TravelMode};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use viafold_kernel::{AccessibilityParams, DecayFunction, Destinations, street_accessibility};

/// How the contribution of a reachable destination varies with travel time.
#[derive(Clone, Copy, Default, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Decay {
    /// Count opportunities reached strictly before the cutoff.
    #[default]
    Step,
    /// Use the cutoff as a half-life.
    Exponential,
    /// Multiply by exp(-rate * time in seconds).
    FixedExponential {
        /// Per second, strictly between zero and one.
        rate: f64,
    },
    /// A ramp centred at the cutoff.
    Linear {
        /// Full width from 0 to 59 minutes.
        width_minutes: i32,
    },
    /// A logistic survival function with the cutoff as median.
    Logistic {
        /// Strictly between zero and 120 minutes.
        standard_deviation_minutes: f64,
    },
}

impl From<Decay> for DecayFunction {
    fn from(d: Decay) -> Self {
        match d {
            Decay::Step => Self::Step,
            Decay::Exponential => Self::Exponential,
            Decay::FixedExponential { rate } => Self::FixedExponential {
                decay_constant: rate,
            },
            Decay::Linear { width_minutes } => Self::Linear { width_minutes },
            Decay::Logistic {
                standard_deviation_minutes,
            } => Self::Logistic {
                standard_deviation_minutes,
            },
        }
    }
}

/// A shared search, one or more weighted attributes per destination.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessibilityRequest {
    /// Origins, destinations, sampling and hard routing limits.
    pub query: MatrixRequest,
    /// Up to 16 columns of nonnegative weights in destination order.
    pub opportunities: Vec<Vec<f64>>,
    /// Distinct minutes in 1..=120. Fixed exponential uses `[0]`.
    pub cutoffs: Vec<i32>,
    /// Defaults to cumulative counts.
    #[serde(default)]
    pub decay: Decay,
}

/// Weighted totals for one departure, origin, attribute and percentile.
#[derive(Debug, Serialize)]
pub struct Score<'a> {
    /// Zero-based index of the departure window.
    pub sample: usize,
    /// Start of the window, in seconds since midnight.
    pub departure_s: u32,
    /// Zero-based row index.
    pub origin: usize,
    /// Zero-based attribute index.
    pub opportunity: usize,
    /// Requested percentile.
    pub percentile: i32,
    /// Minutes, in ascending order.
    pub cutoffs: &'a [i32],
    /// Unrounded totals in cutoff order. None for a rejected origin projection.
    pub values: Option<&'a [f64]>,
}

impl Engine {
    /// Compute scores from travel times in seconds before rounding.
    /// A sink error ends the search. Discard partial request output.
    pub fn accessibility(
        &self,
        q: &AccessibilityRequest,
        emit: impl FnMut(Score<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.accessibility_with_cancel(q, &crate::CancelToken::new(), emit)
    }

    /// As [accessibility](Self::accessibility), with cancellation during routing
    /// and between rows. Discard all rows if this returns an error.
    pub fn accessibility_with_cancel(
        &self,
        q: &AccessibilityRequest,
        cancel: &crate::CancelToken,
        mut emit: impl FnMut(Score<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        crate::checkpoint(cancel)?;
        let m = &q.query;
        if !(1..=16).contains(&q.opportunities.len())
            || q.opportunities.iter().any(|a| {
                a.len() != m.destinations.len()
                    || a.iter().any(|&v| !v.is_finite() || v < 0.)
                    || !a.iter().sum::<f64>().is_finite()
            })
        {
            return Err("expected 1..16 nonnegative finite columns, one weight per destination and a finite total".into());
        }
        let mut a = AccessibilityParams::default();
        a.decay = q.decay.into();
        a.cutoffs = q.cutoffs.clone();
        a.cutoffs.sort_unstable();
        let valid = match q.decay {
            Decay::FixedExponential { .. } => a.cutoffs == [0],
            _ => {
                (1..=12).contains(&a.cutoffs.len())
                    && a.cutoffs.windows(2).all(|c| c[0] < c[1])
                    && a.cutoffs.iter().all(|c| (1..=120).contains(c))
            }
        };
        if !valid {
            return Err(
                "require 1..12 unique cutoffs in 1..120 minutes or [0] for fixed_exponential"
                    .into(),
            );
        }
        let columns = q.opportunities.len() * q.cutoffs.len();
        let Prepared {
            mut params,
            origins,
            destinations,
            allowed_from,
            allowed_to,
            mut rows_per_chunk,
        } = self.prepare(m, columns)?;
        // The street calculator retains one row of seconds per origin in a chunk.
        if m.mode != TravelMode::Transit {
            rows_per_chunk = rows_per_chunk.min((m.cell_budget / destinations.len()).max(1));
        }
        let mut weights = Cow::Borrowed(q.opportunities.as_slice());
        if let Some(cols) = allowed_to
            && cols.contains(&false)
        {
            for attr in weights.to_mut() {
                for (v, &ok) in attr.iter_mut().zip(&cols) {
                    if !ok {
                        *v = 0.;
                    }
                }
            }
        }
        let dest = Destinations::new(&destinations, &weights);
        params.use_cancel(cancel);
        let mut batch = params.batch(m, &origins, &destinations)?;
        let p = &params.transit;
        for (sample, &departure_s) in m.departures_s.iter().enumerate() {
            for (chunk, pts) in origins.chunks(rows_per_chunk).enumerate() {
                crate::checkpoint(cancel)?;
                let start = chunk * rows_per_chunk;
                let result = match &mut batch {
                    Some(b) => {
                        b.accessibility(departure_s as i32, start..start + pts.len(), &weights, &a)
                    }
                    None => street_accessibility(
                        &params.view,
                        pts,
                        &dest,
                        m.mode.street(),
                        &params.street,
                        &p.percentiles,
                        &a,
                    ),
                }
                .map_err(|e| e.to_string())?;
                for (off, row) in result
                    .values()
                    .chunks_exact(result.per_origin())
                    .enumerate()
                {
                    let origin = start + off;
                    let ok = allowed_from.as_ref().is_none_or(|a| a[origin]);
                    for (i, values) in row.chunks_exact(a.cutoffs.len()).enumerate() {
                        crate::checkpoint(cancel)?;
                        emit(Score {
                            sample,
                            departure_s,
                            origin,
                            opportunity: i / p.percentiles.len(),
                            percentile: p.percentiles[i % p.percentiles.len()],
                            cutoffs: result.cutoffs(),
                            values: ok.then_some(values),
                        })?;
                    }
                }
            }
        }
        crate::checkpoint(cancel)
    }
}
