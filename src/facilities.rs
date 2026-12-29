//! Study one routing slice at a time. Both analyses operate on the same
//! demand-to-site direction and keep the detailed clock in integer seconds.
use crate::{
    CancelToken, Decay, Engine, JourneyDuration, JourneyMatrixRequest, MatrixRequest, checkpoint,
};
use serde::{Deserialize, Serialize};
use viafold_kernel::{self as kernel, CostTable, LocationModel};

/// The only two sources of costs for facility studies. Supply a single
/// departure and percentile, or a single detailed departure or deadline.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CostQuery {
    /// Sampled whole minutes.
    Matrix(MatrixRequest),
    /// Detailed door-to-door durations, in seconds.
    JourneyMatrix(JourneyMatrixRequest),
}

/// Accuracy and coverage of the input costs. The number of estimated pairs
/// is absent for a percentile matrix, which does not retain journey evidence.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CostEvidence {
    /// One for detailed journeys, sixty for minute matrices.
    pub resolution_s: u32,
    /// Number of present pairs, before applying a facility cutoff.
    pub reachable: usize,
    /// No feasible travel under the routing limits.
    pub missing: usize,
    /// Detailed pairs using at least one estimated event.
    pub estimated: Option<usize>,
    /// A sampled matrix was evaluated on a network with frequency service.
    pub network_has_frequencies: Option<bool>,
}

impl CostQuery {
    fn dimensions(&self) -> (usize, usize, usize) {
        match self {
            Self::Matrix(q) => (q.origins.len(), q.destinations.len(), q.limits.threads),
            Self::JourneyMatrix(q) => (q.origins.len(), q.destinations.len(), q.limits.threads),
        }
    }

    fn evaluate(
        &self,
        engine: &Engine,
        demand: &[f64],
        cancel: &CancelToken,
    ) -> Result<(CostTable, CostEvidence), String> {
        checkpoint(cancel)?;
        let (n, m, _) = self.dimensions();
        if !(1..=4096).contains(&m) || !(1..=4096).contains(&n) {
            return Err("expected 1..4096 demand points and sites".into());
        }
        check_weights(demand, n, "demand")?;
        let (table, estimated, frequencies) = match self {
            Self::Matrix(q) => {
                if q.departures_s.len() != 1 || q.sampling.percentiles.len() != 1 {
                    return Err("facility studies require one departure and one percentile".into());
                }
                let mut rows = kernel::MinuteRows::new(m).map_err(|e| e.to_string())?;
                let mut frequencies = None;
                engine.matrix_with_cancel(q, cancel, |row| {
                    frequencies = Some(row.network_has_frequencies);
                    rows.push(row.minutes).map_err(|e| e.to_string())
                })?;
                (rows.finish(), None, frequencies)
            }
            Self::JourneyMatrix(q) => {
                if q.at_s.len() != 1 {
                    return Err("facility studies require one departure or arrival deadline".into());
                }
                let mut rows = kernel::SecondRows::new(m).map_err(|e| e.to_string())?;
                let mut count = 0;
                let mut seconds = Vec::with_capacity(m);
                engine.journey_durations_with_cancel(q, cancel, |row| {
                    seconds.clear();
                    for &cell in row.cells {
                        let time = match cell {
                            JourneyDuration::Found { duration_s, estimated } => {
                                count += usize::from(estimated);
                                Some(duration_s)
                            }
                            JourneyDuration::Unreachable => None,
                            JourneyDuration::EstimatesRequired => {
                                return Err("only estimated service for a facility pair, review allow_estimates".into());
                            }
                        };
                        seconds.push(time);
                    }
                    rows.push(&seconds).map_err(|e| e.to_string())
                })?;
                (rows.finish(), Some(count), None)
            }
        };
        checkpoint(cancel)?;
        let reachable = table.n_pairs();
        Ok((
            table,
            CostEvidence {
                resolution_s: if estimated.is_some() { 1 } else { 60 },
                reachable,
                missing: n * m - reachable,
                estimated,
                network_has_frequencies: frequencies,
            },
        ))
    }
}

fn check_weights(weights: &[f64], count: usize, what: &str) -> Result<(), String> {
    if weights.len() != count
        || weights.iter().any(|w| !w.is_finite() || *w < 0.)
        || !weights.iter().sum::<f64>().is_finite()
    {
        return Err(format!(
            "expected {count} finite nonnegative {what} weights and finite total"
        ));
    }
    Ok(())
}

fn one() -> f64 {
    1.0
}
fn enabled() -> bool {
    true
}

/// Selection objective. Cutoffs include the last permitted second.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FacilityModel {
    /// Maximize covered demand with a limited number of units.
    MaxCover {
        /// Maximum new units.
        count: usize,
        /// Maximum cost in seconds.
        cutoff_s: u32,
        /// Positive service capacity per unit at each site.
        #[serde(default)]
        capacity: Option<Vec<f64>>,
        /// Require an exact solution within this node budget.
        #[serde(default)]
        exact_node_limit: Option<u64>,
    },
    /// Seek a small set covering a requested share of total demand.
    SetCover {
        /// Maximum cost in seconds.
        cutoff_s: u32,
        /// Target fraction in (0, 1], default one.
        #[serde(default = "one")]
        share: f64,
    },
    /// Minimize weighted total travel minutes.
    PMedian {
        /// Maximum new sites.
        count: usize,
    },
    /// Minimize the largest travel time, breaking ties by weighted total.
    PCenter {
        /// Maximum new sites.
        count: usize,
    },
}

/// A study on one graph slice. Axes and sites are in input order.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacilityRequest {
    /// Matrix slice. Origins generate demand and destinations serve it.
    pub query: CostQuery,
    /// One finite nonnegative weight per origin.
    pub demand: Vec<f64>,
    /// Destination indices which must stay open.
    #[serde(default)]
    pub existing: Vec<usize>,
    /// Selection objective and its applicable options.
    pub model: FacilityModel,
    /// Improve greedy results with substitutions or remove redundant sites.
    #[serde(default = "enabled")]
    pub improve: bool,
}

/// Results for zero-based sites and demand rows. Inapplicable scores and
/// missing assignments are absent. Read flows for capacitated allocation.
#[derive(Debug, Serialize)]
pub struct FacilityPlan {
    /// Resolution and evidence before siting.
    pub costs: CostEvidence,
    /// Objective name.
    pub model: &'static str,
    /// New sites. A capacitated site may appear more than once.
    pub sites: Vec<usize>,
    /// Improvement at each step of the final ordering.
    pub marginal: Vec<f64>,
    /// Covered weight, new site count, weighted minutes or worst minutes.
    pub objective: f64,
    /// Value of the initial greedy selection.
    pub greedy: f64,
    /// Visited branch-and-bound nodes, present only for a completed proof.
    pub exact_nodes: Option<u64>,
    /// Demand covered by fixed sites alone, for coverage models.
    pub covered_before: Option<f64>,
    /// Total covered demand for coverage models.
    pub covered: Option<f64>,
    /// Upper bound for maximum coverage, including existing sites.
    pub upper_bound: Option<f64>,
    /// Sum of all origin weights.
    pub total_demand: f64,
    /// Positive-demand rows beyond every site under this model.
    pub unservable: Vec<usize>,
    /// Total demand in these rows.
    pub unservable_demand: f64,
    /// Nearest open site at each origin regardless of capacity or cutoff.
    pub nearest: Vec<Option<usize>>,
    /// Travel seconds to the nearest open site at the stated resolution.
    pub nearest_s: Vec<Option<u32>>,
    /// Actual allocated weight per origin if capacity is specified.
    pub served: Vec<f64>,
    /// Actual (origin, destination, amount) assignments with capacities.
    pub flows: Vec<(usize, usize, f64)>,
}

impl FacilityRequest {
    fn params(&self, cancel: &CancelToken) -> Result<kernel::LocationParams, String> {
        let (_, m, threads) = self.query.dimensions();
        let mut p = kernel::LocationParams::default();
        p.n_threads = threads;
        p.cancel = cancel.clone();
        p.swap = self.improve;
        p.existing = self.existing.clone();
        if self.existing.len() >= m
            || self.existing.iter().any(|&j| j >= m)
            || self
                .existing
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != self.existing.len()
        {
            return Err("existing sites must be distinct destination indices with at least one candidate left".into());
        }
        let candidates = m - self.existing.len();
        match &self.model {
            FacilityModel::MaxCover {
                count,
                cutoff_s,
                capacity,
                exact_node_limit,
            } => {
                p.model = LocationModel::MaxCover;
                p.n_facilities = *count;
                p.cutoff = f64::from(*cutoff_s) / 60.0;
                if let Some(cap) = capacity
                    && (cap.len() != m || cap.iter().any(|v| !v.is_finite() || *v <= 0.))
                {
                    return Err("capacity must include a positive value for every site".into());
                }
                if let Some(limit) = exact_node_limit
                    && (candidates > 64 || *limit == 0 || capacity.is_some())
                {
                    return Err("exact coverage requires 1..64 candidates, a positive node budget and no capacity".into());
                }
                p.capacity = capacity.clone();
                p.exact_node_limit = *exact_node_limit;
            }
            FacilityModel::SetCover { cutoff_s, share } => {
                if !(*share > 0. && *share <= 1.) {
                    return Err("share must be in (0,1]".into());
                }
                p.model = LocationModel::SetCover;
                p.cutoff = f64::from(*cutoff_s) / 60.0;
                p.coverage = *share;
            }
            FacilityModel::PMedian { count } => {
                p.model = LocationModel::PMedian;
                p.n_facilities = *count;
            }
            FacilityModel::PCenter { count } => {
                p.model = LocationModel::PCenter;
                p.n_facilities = *count;
            }
        }
        if !(1..=4096).contains(&p.n_facilities)
            || (p.capacity.is_none() && p.n_facilities > candidates)
        {
            return Err(
                "count must be in 1..4096 and fit the available candidates without capacity".into(),
            );
        }
        Ok(p)
    }
}

/// Compare site capacity and the demand reachable in each catchment.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatchmentRequest {
    /// Same origin and destination ordering as [FacilityRequest].
    pub query: CostQuery,
    /// Nonnegative weight at each origin.
    pub demand: Vec<f64>,
    /// Nonnegative supply at each site.
    pub supply: Vec<f64>,
    /// Service threshold in seconds. Use zero only with fixed exponential.
    pub cutoff_s: u32,
    /// Step by default, with inclusive cutoff.
    #[serde(default)]
    pub decay: Decay,
}

/// Two-step floating catchment result.
#[derive(Debug, Serialize)]
pub struct Catchment {
    /// Accuracy of the contributing costs.
    pub costs: CostEvidence,
    /// Supply per unit of demand for each origin.
    pub index: Vec<f64>,
    /// Supply per unit of demand within each site's catchment.
    pub ratio: Vec<f64>,
    /// Weighted demand around each site.
    pub catchment_demand: Vec<f64>,
    /// Supply in catchments with zero weighted demand.
    pub unreached_supply: f64,
}

impl Engine {
    /// Locate facilities using a sampled or detailed routing slice.
    pub fn facilities(&self, q: &FacilityRequest) -> Result<FacilityPlan, String> {
        self.facilities_with_cancel(q, &CancelToken::new())
    }

    /// As [Self::facilities], with cancellation during routing and selection.
    pub fn facilities_with_cancel(
        &self,
        q: &FacilityRequest,
        cancel: &CancelToken,
    ) -> Result<FacilityPlan, String> {
        checkpoint(cancel)?;
        let mut params = q.params(cancel)?;
        let (table, costs) = q.query.evaluate(self, &q.demand, cancel)?;
        // Matrix construction has released its own reservation.
        let workers = self.parallelism.reserve(params.n_threads);
        params.n_threads = workers.count();
        let s = kernel::locate_facilities(&table, &q.demand, &params).map_err(|e| e.to_string())?;
        let finite = |x: f64| x.is_finite().then_some(x);
        Ok(FacilityPlan {
            costs,
            model: s.model.name(),
            sites: s.sites,
            marginal: s.marginal,
            objective: s.objective,
            greedy: s.objective_greedy,
            exact_nodes: s.exact_nodes,
            covered_before: finite(s.covered_before),
            covered: finite(s.covered),
            upper_bound: finite(s.upper_bound),
            total_demand: s.total_demand,
            unservable: s.unservable,
            unservable_demand: s.unservable_demand,
            nearest: s.assigned_site,
            nearest_s: s
                .assigned_minutes
                .into_iter()
                .map(|t| finite(t).map(|minutes| (minutes * 60.).round() as u32))
                .collect(),
            served: s.served,
            flows: s.flows,
        })
    }

    /// Compute two-step supply-to-demand ratios for all sites.
    pub fn catchment(&self, q: &CatchmentRequest) -> Result<Catchment, String> {
        self.catchment_with_cancel(q, &CancelToken::new())
    }

    /// As [Self::catchment], with cancellation during routing and aggregation.
    pub fn catchment_with_cancel(
        &self,
        q: &CatchmentRequest,
        cancel: &CancelToken,
    ) -> Result<Catchment, String> {
        checkpoint(cancel)?;
        check_weights(&q.supply, q.query.dimensions().1, "supply")?;
        if (q.cutoff_s == 0) != matches!(q.decay, Decay::FixedExponential { .. }) {
            return Err("fixed exponential requires zero cutoff_s, other decays require a positive cutoff_s".into());
        }
        let mut p = kernel::FloatingCatchmentParams::default();
        p.cutoff = f64::from(q.cutoff_s) / 60.0;
        p.decay = q.decay.into();
        p.cancel = cancel.clone();
        let (table, costs) = q.query.evaluate(self, &q.demand, cancel)?;
        let result = kernel::floating_catchment(&table, &q.demand, &q.supply, &p)
            .map_err(|e| e.to_string())?;
        Ok(Catchment {
            costs,
            index: result.index,
            ratio: result.ratio,
            catchment_demand: result.catchment_demand,
            unreached_supply: result.unreached_supply,
        })
    }
}
