//! Solve one destination at a time. One backward scan per line and
//! remaining boarding count. Only the previous round needs full labels.

use super::choice::{Boarding, Choice, Plan, Ride, Strategies, END};
use super::supply::Line;
use super::transfer::{Change, Transfers, Verified};
use super::{invalid, Result, Shared};
use crate::options::search::{Network, StopLeg};
use crate::transit::{bitset::BitSet, links::Vehicle};

pub(super) struct Model<'s, 'a> {
    pub sh: &'s Shared<'a>,
    pub sn: &'s Network<'a>,
    pub lines: &'s [Line],
    /// Wait in seconds multiplied by the number of departures.
    pub delay: f64,
}

pub(super) struct Round {
    pub wait: Vec<Option<Plan>>,
    options: Vec<Boarding>,
}

impl Round {
    pub fn choices(&self, stop: u32) -> &[Boarding] {
        let start = self.options.partition_point(|b| b.at < stop);
        let row = &self.options[start..];
        &row[..row.partition_point(|b| b.at == stop)]
    }
}

pub(super) struct Solution {
    pub wait: Vec<Option<Plan>>,
    pub strategies: Strategies,
}

#[derive(Clone, Copy)]
struct Aboard {
    exit: Plan,
    alight: u32,
    section: u32,
    seconds: f64,
}

impl Aboard {
    fn boarding(self, line: u32, at: u32, from: u32, count: f64) -> Boarding {
        let mut cost = self.exit.cost;
        cost.riding_s += self.seconds;
        cost.boardings += 1.;
        Boarding {
            at,
            ride: Ride {
                line,
                from,
                to: self.alight,
                section: self.section,
                next: self.exit.group,
                seconds: self.seconds,
            },
            count,
            cost,
        }
    }
}

pub(super) fn better(a: Plan, b: Option<Plan>) -> bool {
    b.is_none_or(|old| a.cost.rank(&old.cost).is_lt())
}

impl Aboard {
    /// Compare staying seated to leaving at this call, including any
    /// downstream boarding choices. Do not charge a new boarding here.
    fn offer(self, current: &mut Option<Self>) {
        let rank = |ride: Self| {
            let mut cost = ride.exit.cost;
            cost.riding_s += ride.seconds;
            cost
        };
        if current.is_none_or(|old| rank(self).rank(&rank(old)).is_lt()) {
            *current = Some(self);
        }
    }
}

/// One stop label per round where rules allow it. A route or trip
/// selector on the inbound side invalidates that sharing at this stop.
struct Exits<'a> {
    walk: &'a [i32],
    previous: Option<&'a Round>,
    transfers: &'a mut Transfers,
    strategies: &'a mut Strategies,
    verified: &'a Verified,
    cached: Vec<Option<Plan>>,
    done: BitSet,
}

impl Exits<'_> {
    fn best(&mut self, model: &Model, vehicle: Vehicle, from: u32) -> Result<Option<Plan>> {
        let at = from as usize;
        let walk = self.walk[at];
        let egress = (walk >= 0).then(|| Plan::walk(walk));
        let Some(prev) = self.previous else {
            return Ok(egress);
        };
        if self.done.get(at) {
            return Ok(self.cached[at]);
        }
        let best = self.transfers.best(
            model,
            prev,
            Change {
                vehicle,
                from,
                egress,
            },
            self.verified,
            self.strategies,
        )?;
        let changes = &model.sn.layer.changes;
        if !changes.depends_on_arrival(from) && !changes.depends_on_route(from) {
            self.cached[at] = best;
            self.done.set(at);
        }
        Ok(best)
    }

    /// The rate is fixed by the original boarding. From its last arrival
    /// every reachable exit on a continuation has one absolute clock.
    /// Include layovers in the elapsed ride and keep the chosen branch.
    fn through(&mut self, model: &Model, line: &Line) -> Result<Option<Aboard>> {
        let Some(first) = line.sections.first() else {
            return Ok(None);
        };
        let mut tail = None;
        for (index, section) in line.sections.iter().enumerate() {
            let (p, t) = section.vehicle;
            let pattern = &model.sn.layer.patterns[p as usize];
            let trip = &pattern.trips[t as usize];
            for i in 1..pattern.stops.len() {
                if i % 1024 == 1 {
                    model.sh.p.cancel.check()?;
                }
                if !pattern.dropoffs[i] {
                    continue;
                }
                let Some(exit) = self.best(model, section.vehicle, pattern.stops[i])? else {
                    continue;
                };
                let at = trip.clock(i, false, model.sn.cfg.timing.equal_stops);
                if at < section.prior_arrival {
                    return Err(invalid("non-monotone assignment continuation"));
                }
                Aboard {
                    exit,
                    section: index as u32,
                    alight: i as u32,
                    seconds: f64::from(at) - f64::from(first.prior_arrival),
                }
                .offer(&mut tail);
            }
        }
        Ok(tail)
    }

    fn scan(
        &mut self,
        model: &Model,
        options: &mut Vec<Boarding>,
        starts: Option<&BitSet>,
    ) -> Result<()> {
        for (index, line) in model.lines.iter().enumerate() {
            if index % 1024 == 0 {
                model.sh.p.cancel.check()?;
            }
            let pattern = &model.sn.layer.patterns[line.pattern as usize];
            // Only a pickup reachable on foot can start a journey.
            // Every later alighting or continuation must still compete,
            // even if its own platform cannot be reached from an origin.
            let first = if let Some(starts) = starts {
                let Some(i) = (0..pattern.stops.len() - 1)
                    .find(|&i| pattern.pickups[i] && starts.get(pattern.stops[i] as usize))
                else {
                    continue;
                };
                i
            } else {
                0
            };
            let mut next = self.through(model, line)?;
            // At each position, next is the best ride that departs
            // here. Stay aboard past a stop with no drop-off.
            for i in (first..pattern.stops.len()).rev() {
                if i % 1024 == 0 {
                    model.sh.p.cancel.check()?;
                }
                let stop = pattern.stops[i];
                let terminal = i + 1 == pattern.stops.len();
                if pattern.pickups[i] && !terminal && starts.is_none_or(|s| s.get(stop as usize)) {
                    if let Some(a) = next {
                        options.push(a.boarding(index as u32, stop, i as u32, line.departures));
                    }
                }
                if i == first {
                    break;
                }
                let t = line.times[i];
                if !terminal {
                    if let Some(ride) = &mut next {
                        ride.seconds += t.dwell;
                    }
                }
                if pattern.dropoffs[i] {
                    if let Some(exit) = self.best(model, (line.pattern, line.trip), stop)? {
                        Aboard {
                            exit,
                            section: END,
                            alight: i as u32,
                            seconds: 0.,
                        }
                        .offer(&mut next);
                    }
                }
                if let Some(ride) = &mut next {
                    ride.seconds += t.run;
                }
            }
        }
        Ok(())
    }
}

impl Model<'_, '_> {
    pub fn solve(
        &self,
        egress: &[StopLeg],
        verified: &Verified,
        starts: &BitSet,
    ) -> Result<Solution> {
        let n = self.sn.layer.n_stops();
        let mut walk = vec![-1; n];
        for leg in egress {
            let at = &mut walk[leg.stop as usize];
            if *at < 0 || leg.secs < *at {
                *at = leg.secs;
            }
        }
        let mut strategies = Strategies::default();
        let mut previous = None;
        let mut transfers = Transfers::default();
        let mut options = Vec::new();
        let mut sort = super::order::Order::default();
        for round in 1..=self.sn.cfg.max_rides {
            self.sh.p.cancel.check()?;
            let cache = if previous.is_some() { n } else { 0 };
            Exits {
                walk: &walk,
                previous: previous.as_ref(),
                transfers: &mut transfers,
                verified,
                strategies: &mut strategies,
                cached: vec![None; cache],
                done: BitSet::new(cache),
            }
            .scan(
                self,
                &mut options,
                (round == self.sn.cfg.max_rides).then_some(starts),
            )?;
            // No earlier transfer can consult these labels after the scan.
            drop(previous.take());
            self.sh.p.cancel.check()?;
            sort.sort(n, &mut options, &self.sh.p.cancel)?;
            let mut wait = vec![None; n];
            for (i, row) in options.chunk_by(|a, b| a.at == b.at).enumerate() {
                if i % 1024 == 0 {
                    self.sh.p.cancel.check()?;
                }
                let best = Choice::select(row, self.delay, &[], 0)
                    .ok_or_else(|| invalid("empty boarding strategy"))?;
                if best.cost.total_s() <= f64::from(self.sn.cfg.max_t) {
                    wait[row[0].at as usize] = Some(strategies.keep(row, &[], best)?);
                }
            }
            if options.is_empty() || round == self.sn.cfg.max_rides {
                return Ok(Solution { wait, strategies });
            }
            // Unconstrained transfers reuse the best plan. Only retain
            // individual boarding alternatives where a rule can exclude it.
            if self.sn.layer.changes.constrains_changes() {
                options.retain(|b| self.sn.layer.changes.applies_to(b.at));
            } else {
                options.clear();
            }
            let retained = if options.is_empty() {
                Vec::new()
            } else {
                std::mem::take(&mut options)
            };
            previous = Some(Round {
                wait,
                options: retained,
            });
        }
        unreachable!("at least one boarding round")
    }
}
