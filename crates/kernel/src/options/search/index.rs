// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! One bounded service index per immutable network. Keep the vehicle
//! clocks across walking policy changes. Share incoming distances only
//! within a proven interval. Each new policy gets fresh destination bounds.
use super::{periods, station_costs, Config, FareModel, Network, PatternRun, Runs, TransitLayer};
use crate::options::bounds::Graph;
use std::sync::{Arc, Mutex};

/// Only pattern/trip indices and admissible lower-bound edges survive a
/// query. The key compares exact masks, so dates with the same services
/// may share work without storing a date or any passenger information.
#[derive(Clone, Default)]
pub(crate) struct Cache(Arc<Mutex<Option<Index>>>);

struct Index {
    allowed: Vec<bool>,
    active: Vec<bool>,
    equal_stops: bool,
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
    fn same_service(&self, allowed: &[bool], active: &[bool], cfg: &Config) -> bool {
        self.equal_stops == cfg.timing.equal_stops
            && self.active == active
            && self.allowed == allowed
    }

    fn payload(&self) -> usize {
        std::mem::size_of_val(&*self.runs)
            + self
                .runs
                .iter()
                .flatten()
                .map(|r| (r.sched.len() + r.freq.len()) * size_of::<u32>() + r.periods.payload())
                .sum::<usize>()
            + self.links.payload()
            + self.allowed.capacity()
            + self.active.capacity()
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
        cache: &Cache,
    ) -> Result<Self, String> {
        Self::prepare(
            layer,
            transfers,
            allowed,
            active,
            Purpose::Journey(fare),
            cfg,
            cache,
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
        cache: &Cache,
    ) -> Result<Self, String> {
        Self::prepare(
            layer,
            transfers,
            allowed,
            active,
            Purpose::Rates,
            cfg,
            cache,
        )
    }

    fn prepare(
        layer: &'a TransitLayer,
        transfers: &'a crate::transit::speed::Transfers,
        allowed: &[bool],
        active: &[bool],
        purpose: Purpose<'a>,
        cfg: Config,
        cache: &Cache,
    ) -> Result<Self, String> {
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
        let station = station_costs(layer, cfg.timing);
        // Acquire immutable references only. Repricing can visit the
        // street graph, so release the lock before building any rows.
        let prior = cache.0.lock().ok().and_then(|guard| {
            let hit = guard
                .as_ref()
                .filter(|x| x.same_service(allowed, active, &cfg))?;
            Some((
                Arc::clone(&hit.runs),
                Arc::clone(&hit.links),
                walks.and_then(|_| hit.graph.clone()),
                walks.is_none() || hit.walks == walks,
            ))
        });

        let (runs, links, graph, ready) = match prior {
            Some(parts) => parts,
            None => (
                active_patterns(layer, allowed, active, cfg.timing.equal_stops)?,
                Arc::new(Runs::new(layer, allowed, active)),
                None,
                false,
            ),
        };
        let mut net = Network {
            margin: None,
            station: station.into(),
            layer,
            transfers,
            fare,
            cfg,
            runs,
            links,
            graph,
        };
        if ready {
            return Ok(net);
        }
        if walks.is_some() {
            net.graph = match &net.graph {
                Some(prior) => prior.reprice(&net),
                None => Graph::new(&net),
            }
            .map(Arc::new);
        }
        let entry = Index {
            allowed: allowed.to_vec(),
            active: active.to_vec(),
            equal_stops: net.cfg.timing.equal_stops,
            walks,
            runs: Arc::clone(&net.runs),
            links: Arc::clone(&net.links),
            graph: net.graph.clone(),
        };
        if !net.transfers.cancelled() && entry.payload() <= 16 * 1024 * 1024 {
            let previous = cache.0.lock().ok().and_then(|mut slot| {
                // A concurrent journey may have completed the index while
                // we prepared rates. Keep its extra work on the same service.
                if walks.is_none()
                    && slot
                        .as_ref()
                        .is_some_and(|s| s.same_service(allowed, active, &net.cfg))
                {
                    return None;
                }
                slot.replace(entry)
            });
            drop(previous);
        }
        Ok(net)
    }
}

fn active_patterns(
    layer: &TransitLayer,
    allowed: &[bool],
    active: &[bool],
    equal_stops: bool,
) -> Result<Arc<[Option<PatternRun>]>, String> {
    if let Some((trip, h)) = layer.non_positive_headway() {
        return Err(format!(
            "trip '{trip}' runs by frequency with a headway_secs of {h}, which cannot be \
                 boarded"
        ));
    }
    let runs = layer
        .patterns
        .iter()
        .enumerate()
        .map(|(pi, p)| {
            if !allowed[pi] {
                return None;
            }
            let mut sched = Vec::new();
            let mut freq = Vec::new();
            for (ti, t) in p.trips.iter().enumerate() {
                if !active[t.service as usize] || t.departures().len() != p.stops.len() {
                    continue;
                }
                if t.is_frequency() {
                    freq.push(ti as u32);
                } else {
                    sched.push(ti as u32);
                }
            }
            if sched.is_empty() && freq.is_empty() {
                return None;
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
            Some(PatternRun {
                any_exact_period,
                periods,
                sched: sched.into_boxed_slice(),
                freq: freq.into_boxed_slice(),
                fifo,
                strict_fifo,
            })
        })
        .collect();
    Ok(runs)
}
