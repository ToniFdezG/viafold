// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! One bounded service index per immutable network. Keep the vehicle
//! clocks across walking policy changes. Share incoming distances only
//! within a proven interval. Each new policy gets fresh destination bounds.
use super::{periods, station_costs, Config, FareModel, Network, PatternRun, Runs, TransitLayer};
use crate::options::bounds::Graph;
use crate::transit::{PATTERNS_PER_CHECK, RECORDS_PER_CHECK};
use crate::{CancelToken, RouteError};
use std::sync::Arc;

mod cache;
pub(crate) use cache::Cache;
use cache::{Action, Reader};

#[derive(PartialEq, Eq)]
struct Service {
    allowed: Box<[bool]>,
    active: Box<[bool]>,
    equal_stops: bool,
}

impl Service {
    fn matches(&self, allowed: &[bool], active: &[bool], equal_stops: bool) -> bool {
        self.equal_stops == equal_stops
            && self.active.as_ref() == active
            && self.allowed.as_ref() == allowed
    }

    fn bytes(&self) -> usize {
        self.allowed.len() + self.active.len()
    }
}

struct Index {
    service: Arc<Service>,
    // A rates-only query has not attempted to build a routing graph.
    // A full query can also have no graph after exceeding the budget.
    walks: Option<WalkKey>,
    runs: Arc<[Option<PatternRun>]>,
    links: Arc<Runs>,
    graph: Option<Arc<Graph>>,
}

#[derive(Clone, Copy, PartialEq)]
struct WalkKey {
    transfer_rate: Option<crate::transit::station::Rate>,
    walk_mms: i32,
    max_transfer_mm: i32,
}

impl Index {
    fn payload(&self) -> usize {
        std::mem::size_of_val(&*self.runs)
            + self
                .runs
                .iter()
                .flatten()
                .map(|r| (r.sched.len() + r.freq.len()) * size_of::<u32>() + r.periods.payload())
                .sum::<usize>()
            + self.links.payload()
            + self.service.bytes()
            + self.graph.as_ref().map_or(0, |g| g.payload())
    }
}

enum Purpose<'a> {
    Journey(Option<FareModel<'a>>),
    Rates,
}

impl<'a> Network<'a> {
    /// `allowed[p]`: pattern `p` is of a mode asked for; `active[s]`:
    /// service `s` runs on the date. Errors on a frequency entry with a
    /// headway that is not positive (R5 fails such a network too).
    pub(crate) fn new(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        allowed: &[bool],
        active: &[bool],
        fare: Option<FareModel<'a>>,
        cfg: Config,
        reader: Reader<'_>,
    ) -> Result<Self, RouteError> {
        Self::prepare(
            layer,
            transfers,
            allowed,
            active,
            Purpose::Journey(fare),
            cfg,
            reader,
        )
    }

    /// Share the active vehicles and linked trips. Do not construct or
    /// replace any walking bounds for a service-rate assignment.
    pub(crate) fn for_rates(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        allowed: &[bool],
        active: &[bool],
        cfg: Config,
        reader: Reader<'_>,
    ) -> Result<Self, RouteError> {
        Self::prepare(
            layer,
            transfers,
            allowed,
            active,
            Purpose::Rates,
            cfg,
            reader,
        )
    }

    fn prepare(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        allowed: &[bool],
        active: &[bool],
        purpose: Purpose<'a>,
        cfg: Config,
        reader: Reader<'_>,
    ) -> Result<Self, RouteError> {
        let (fare, walks) = match purpose {
            Purpose::Journey(fare) => (
                fare,
                Some(WalkKey {
                    transfer_rate: transfers.rate(),
                    walk_mms: cfg.walk_mms,
                    max_transfer_mm: cfg.max_transfer_mm,
                }),
            ),
            Purpose::Rates => (None, None),
        };
        let cancel = reader.cancel;
        let selection = reader.lookup(allowed, active, cfg.timing.equal_stops, walks)?;
        let (runs, links, graph) = match selection.prior {
            Some(hit) => (
                Arc::clone(&hit.runs),
                Arc::clone(&hit.links),
                walks.and_then(|_| hit.graph.clone()),
            ),
            None => (
                active_patterns(layer, allowed, active, cfg.timing.equal_stops, cancel)?,
                Arc::new(Runs::new(layer, allowed, active, cancel)?),
                None,
            ),
        };
        let mut net = Network {
            margin: None,
            station: station_costs(layer, cfg.timing).into(),
            layer,
            transfers,
            fare,
            cfg,
            runs,
            links,
            graph,
        };
        if !matches!(selection.action, Action::Reuse) && walks.is_some() {
            cancel.check()?;
            net.graph = match &net.graph {
                Some(prior) => prior.reprice(&net),
                None => Graph::new(&net),
            }
            .map(Arc::new);
        }
        cancel.check()?;
        if let Action::Prepare(reservation) = selection.action {
            if !net.transfers.cancelled() {
                reservation.publish(&net);
            }
        }
        Ok(net)
    }
}

fn active_patterns(
    layer: &TransitLayer,
    allowed: &[bool],
    active: &[bool],
    equal_stops: bool,
    cancel: &CancelToken,
) -> Result<Arc<[Option<PatternRun>]>, RouteError> {
    if let Some((trip, h)) = layer.non_positive_headway(cancel)? {
        return Err(RouteError::Invalid(format!(
            "trip '{trip}' runs by frequency with a headway_secs of {h}, which cannot be \
                 boarded"
        )));
    }
    layer
        .patterns
        .iter()
        .enumerate()
        .map(|(pi, p)| {
            cancel.check_every(pi, PATTERNS_PER_CHECK)?;
            if !allowed[pi] {
                return Ok(None);
            }
            let mut sched = Vec::new();
            let mut freq = Vec::new();
            for (ti, t) in p.trips.iter().enumerate() {
                cancel.check_every(ti, RECORDS_PER_CHECK)?;
                if !active[t.service as usize] {
                    continue;
                }
                t.check_stop_count(p.stops.len())
                    .map_err(RouteError::Invalid)?;
                if t.is_frequency() {
                    freq.push(ti as u32);
                } else {
                    sched.push(ti as u32);
                }
            }
            if sched.is_empty() && freq.is_empty() {
                return Ok(None);
            }
            // Recheck monotonicity on the selected clocks, including
            // interpolated ones. Equal evidence across vehicles means
            // strict routing can reject an entire call at a time.
            let fifo = if freq.is_empty() {
                sched.windows(2).all(|w| {
                    let (a, b) = (&p.trips[w[0] as usize], &p.trips[w[1] as usize]);
                    let shared = a.times.shared() && b.times.shared();
                    if equal_stops && (!a.evidence.is_empty() || !b.evidence.is_empty()) {
                        (0..p.stops.len()).all(|i| {
                            a.clock(i, true, true) <= b.clock(i, true, true)
                                && (shared || a.clock(i, false, true) <= b.clock(i, false, true))
                        })
                    } else {
                        a.departures()
                            .iter()
                            .zip(b.departures())
                            .all(|(x, y)| x <= y)
                            && (shared
                                || a.arrivals().iter().zip(b.arrivals()).all(|(x, y)| x <= y))
                    }
                })
            } else {
                sched.is_empty() && freq.len() == 1
            };
            let fifo = fifo && !layer.changes.needs_all_trips(&p.stops);
            let strict_fifo = fifo
                && sched
                    .windows(2)
                    .all(|w| p.trips[w[0] as usize].evidence == p.trips[w[1] as usize].evidence)
                && freq
                    .iter()
                    .all(|&t| p.trips[t as usize].frequencies.iter().all(|f| f.exact));
            let any_exact_period = freq
                .iter()
                .any(|&t| p.trips[t as usize].frequencies.iter().any(|f| f.exact));
            let periods = periods::Periods::new(p, &mut freq, equal_stops);
            Ok(Some(PatternRun {
                any_exact_period,
                periods,
                sched: sched.into_boxed_slice(),
                freq: freq.into_boxed_slice(),
                fifo,
                strict_fifo,
            }))
        })
        .collect()
}
