//! A transfer can only increase the optimistic station-to-station cost.
//! Check actual directed walks selected by demand, then re-solve until
//! none increases. Published transfer rules apply at every iteration.

use super::choice::{Choice, Plan, Strategies};
use super::strategy::{better, Model, Round};
use super::{invalid, Result};
use crate::itinerary::options::endpoints::Walks;
use crate::options::search::Network;
use crate::transit::links::Vehicle;
use crate::transit::rules::Call;
use crate::RouteError;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Verified(HashMap<(u32, u32), i32>);

impl Verified {
    pub fn check(&mut self, model: &Model, from: u32, to: u32) -> Result<bool> {
        let sn = model.sn;
        let key = (from, to);
        if from == to || !sn.replay_transfer(from, to) || self.0.contains_key(&key) {
            return Ok(false);
        }
        if self.0.len() >= 262_144 {
            return Err(invalid(
                "frequency assignment exceeds the verified transfer limit",
            ));
        }
        let planner = model.sh.planner.as_ref().expect("transit dispatch");
        let time = Walks::transfer(model.sh.walks, planner, key, None);
        model.sh.p.cancel.check()?;
        self.0.insert(key, time);
        let transfers = sn
            .transfers
            .row(from as usize)
            .ok_or(RouteError::Cancelled)?;
        Ok(transfers
            .iter()
            .any(|&(s, mm)| s == to && time > mm / sn.cfg.walk_mms))
    }
}

#[derive(Default)]
pub(super) struct Transfers {
    ready: Vec<i32>,
    thresholds: Vec<i32>,
    work: usize,
}

fn call<'a>(sn: &'a Network, (p, t): Vehicle, stop: u32) -> Call<'a> {
    let pattern = &sn.layer.patterns[p as usize];
    Call {
        stop,
        route: &pattern.route_id,
        trip: &pattern.trips[t as usize].trip_id,
    }
}

pub(super) struct Change {
    pub vehicle: Vehicle,
    pub from: u32,
    pub egress: Option<Plan>,
}

impl Transfers {
    fn charge_work(work: &mut usize, n: usize) -> Result<()> {
        *work += n;
        if *work > 16_000_000 {
            return Err(invalid(
                "frequency assignment exceeds the transfer rule work limit",
            ));
        }
        Ok(())
    }

    pub fn best(
        &mut self,
        model: &Model,
        previous: &Round,
        change: Change,
        verified: &Verified,
        strategies: &mut Strategies,
    ) -> Result<Option<Plan>> {
        let Change {
            vehicle,
            from,
            egress,
        } = change;
        let sn = model.sn;
        let mut best = egress;
        let rules = &sn.layer.changes;
        let timing = sn.cfg.timing;
        let slack = i32::from(timing.transfer_slack_s);
        let own = std::iter::once((from, 0));
        let links = sn
            .transfers
            .row(from as usize)
            .ok_or(RouteError::Cancelled)?;
        for (i, (to, mm)) in own
            .chain(links.iter().copied().filter(|&(s, _)| s != from))
            .enumerate()
        {
            if i > 0 && i % 1024 == 0 {
                model.sh.p.cancel.check()?;
            }
            let Some(pool) = previous.wait[to as usize] else {
                continue;
            };
            if mm > sn.cfg.max_transfer_mm {
                continue;
            }
            let walk = if from == to {
                0
            } else {
                let lower = mm / sn.cfg.walk_mms;
                let seconds = verified
                    .0
                    .get(&(from, to))
                    .copied()
                    .unwrap_or(lower)
                    .max(lower);
                sn.transfer_seconds(from, to, seconds)
            };
            if walk > sn.cfg.max_transfer_mm / sn.cfg.walk_mms {
                continue;
            }
            let base = walk.saturating_add(slack);
            let any = pool.approach(walk, base);
            if best.is_some_and(|b| b.cost.total_s() < any.cost.total_s()) {
                continue;
            }
            if !rules.constrains_changes() || !rules.applies_from(from) || !rules.applies_to(to) {
                if better(any, best) {
                    best = Some(any);
                }
                continue;
            }

            // Routes can have different boarding minima at the same
            // platform. A strategy first chooses when to be ready and
            // then takes the first suitable line. Between two distinct
            // minima the eligible set stays constant.
            let row = previous.choices(to);
            self.ready.clear();
            self.thresholds.clear();
            Self::charge_work(&mut self.work, row.len())?;
            let arrival = call(sn, vehicle, from);
            for (i, b) in row.iter().enumerate() {
                if i % 1024 == 0 {
                    model.sh.p.cancel.check()?;
                }
                let line = &model.lines[b.ride.line as usize];
                let depart = call(sn, (line.pattern, line.trip), to);
                let minimum = rules.minimum(Call { ..arrival }, depart);
                let threshold = base.max(if timing.slack_after_minimum {
                    minimum.saturating_add(slack)
                } else {
                    minimum
                });
                self.ready.push(threshold);
                if threshold < i32::MAX {
                    self.thresholds.push(threshold);
                }
            }
            self.thresholds.sort_unstable();
            self.thresholds.dedup();
            if self.thresholds.is_empty() {
                continue;
            }
            if self.thresholds.len() == 1 && !self.ready.contains(&i32::MAX) {
                let next = pool.approach(walk, self.thresholds[0]);
                if better(next, best) {
                    best = Some(next);
                }
                continue;
            }
            let mut selected = None;
            for &ready in &self.thresholds {
                Self::charge_work(&mut self.work, row.len())?;
                model.sh.p.cancel.check()?;
                if let Some(c) = Choice::select(row, model.delay, &self.ready, ready) {
                    let plan = Plan {
                        group: pool.group,
                        cost: c.cost,
                    }
                    .approach(walk, ready);
                    if better(plan, best) {
                        best = Some(plan);
                        selected = Some((c, ready));
                    }
                }
            }
            if let Some((c, ready)) = selected {
                best = Some(strategies.keep(row, &self.ready, c)?.approach(walk, ready));
            }
        }
        Ok(best)
    }
}
