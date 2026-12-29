//! Load positive demand in reverse group order. Successors always use
//! fewer remaining boardings, so each waiting group is processed once.

use super::choice::{Plan, Ride, END};
use super::strategy::{better, Model, Solution};
use super::transfer::Verified;
use super::{
    invalid, key, FrequencyDemand, FrequencyResult, FrequencyRide, Result, MAX_CALLS, MAX_RIDES,
};
use crate::itinerary::options::{StopLeg, StopPaths, ViaOrders};
use crate::street::link::find_split;
use crate::transit::bitset::BitSet;

struct Origin {
    range: std::ops::Range<usize>,
    access: Vec<StopLeg>,
    direct: Option<Plan>,
}

impl Model<'_, '_> {
    pub fn assign(
        &self,
        demand: &[FrequencyDemand],
        dest: &[usize],
        verified: &mut Verified,
        result: &mut FrequencyResult,
    ) -> Result<()> {
        let sh = self.sh;
        let cancel = &sh.p.cancel;
        let planner = sh.planner.as_ref().expect("transit dispatch");
        let paths = StopPaths::from_planner(planner, self.sn, sh.walks);
        let mut scratch = Vec::new();
        let mut via = ViaOrders::as_stated();
        let d = demand[dest[0]].destination;
        let limit = sh.ip.direct_limit_s(sh.p.timing.direct_walk_s);
        let (_, _, egress) = paths.egress(d, &mut scratch, &mut via)?;
        cancel.check()?;
        let mut origins = Vec::new();
        let mut count = 0;
        let mut start = 0;
        for group in dest.chunk_by(|&i, &j| key(demand[i].origin) == key(demand[j].origin)) {
            let o = demand[group[0]].origin;
            let direct = if o == d {
                find_split(sh.net, o.0, o.1, sh.p.mode, &mut scratch).map(|_| Plan::walk(0))
            } else {
                crate::itinerary::direct_path(sh.net, sh.ip, o, d, &mut scratch, &mut via, limit)
                    .filter(|p| p.duration <= limit)
                    .map(|p| Plan::walk(p.duration))
            };
            let access = if egress.is_empty() || self.lines.is_empty() || o == d {
                Vec::new()
            } else {
                paths.access(o, &mut scratch, &mut via).1
            };
            cancel.check()?;
            count += access.len();
            if count > MAX_CALLS {
                return Err(invalid("frequency assignment exceeds the access leg limit"));
            }
            let end = start + group.len();
            origins.push(Origin {
                range: start..end,
                access,
                direct,
            });
            start = end;
        }
        if count == 0 {
            for origin in origins {
                for &i in &dest[origin.range] {
                    result.pairs[i] = origin.direct.map(|v| v.cost);
                }
            }
            return Ok(());
        }
        // The last backward round is used exclusively for initial
        // boardings. Every origin in this sparse group contributes.
        let mut starts = BitSet::new(self.sn.layer.n_stops());
        for o in &origins {
            for leg in &o.access {
                starts.set(leg.stop as usize);
            }
        }
        let base = result.rides.len();
        loop {
            cancel.check()?;
            let solution = self.solve(&egress, verified, &starts)?;
            let mut weights = vec![0.; solution.strategies.groups.len()];
            let mut first = BitSet::new(weights.len());
            for o in &origins {
                cancel.check()?;
                let mut best = o.direct;
                let slack = i32::from(sh.p.timing.board_slack_s);
                for leg in &o.access {
                    if let Some(wait) = solution.wait[leg.stop as usize] {
                        let option = wait.approach(leg.secs, leg.secs + slack);
                        if option.cost.total_s() <= f64::from(self.sn.cfg.max_t)
                            && better(option, best)
                        {
                            best = Some(option);
                        }
                    }
                }
                for &i in &dest[o.range.clone()] {
                    result.pairs[i] = best.map(|b| b.cost);
                    if let Some(b) = best.filter(|b| b.group != END) {
                        let g = b.group as usize;
                        weights[g] += demand[i].passengers;
                        first.set(g);
                    }
                }
            }
            if self.load(&solution, weights, first, verified, &mut result.rides)? {
                break;
            }
            // Never mix an optimistic allocation with the corrected one.
            result.rides.truncate(base);
        }
        Ok(())
    }

    fn load(
        &self,
        solution: &Solution,
        mut weights: Vec<f64>,
        first: BitSet,
        verified: &mut Verified,
        output: &mut Vec<FrequencyRide>,
    ) -> Result<bool> {
        let mut valid = true;
        let strategies = &solution.strategies;
        for g in (0..weights.len()).rev() {
            if g % 1024 == 0 {
                self.sh.p.cancel.check()?;
            }
            let total = weights[g];
            if total == 0. {
                continue;
            }
            if !total.is_finite() {
                return Err(invalid("frequency assignment exceeds passenger limits"));
            }
            let rides = strategies.rides(g);
            let mut remaining = total;
            for (i, r) in rides.iter().enumerate() {
                let line = &self.lines[r.line as usize];
                let passengers = if i + 1 == rides.len() {
                    remaining
                } else {
                    let share =
                        (total * (line.departures / strategies.groups[g].count)).min(remaining);
                    remaining -= share;
                    share
                };
                if passengers <= 0. {
                    return Err(invalid(
                        "frequency assignment share is below numeric precision",
                    ));
                }
                let transfer_from = self.sections(*r, passengers, first.get(g), output)?;
                if r.next != END {
                    let next = r.next as usize;
                    let outgoing = strategies.rides(next)[0];
                    let target = &self.lines[outgoing.line as usize];
                    let to = self.sn.layer.patterns[target.pattern as usize].stops
                        [outgoing.from as usize];
                    valid &= !verified.check(self, transfer_from, to)?;
                    weights[next] += passengers;
                }
            }
        }
        Ok(valid)
    }

    /// Walk the selected branch back to the original boarding. Report
    /// every section once and attribute terminal dwell to the next line.
    /// The actual alighting platform determines the transfer walk.
    fn sections(
        &self,
        ride: Ride,
        passengers: f64,
        first: bool,
        out: &mut Vec<FrequencyRide>,
    ) -> Result<u32> {
        let line = &self.lines[ride.line as usize];
        let patterns = &self.sn.layer.patterns;
        let mut index = ride.section;
        let mut to = ride.to;
        let mut at_exit = None;
        let mut seconds = ride.seconds;
        while index != END {
            if out.len() >= MAX_RIDES {
                return Err(invalid("frequency assignment exceeds the ride limit"));
            }
            if out.len().is_multiple_of(1024) {
                self.sh.p.cancel.check()?;
            }
            let section = &line.sections[index as usize];
            let (pattern, sample_trip) = section.vehicle;
            let p = &patterns[pattern as usize];
            let t = &p.trips[sample_trip as usize];
            let arrival = t.clock(to as usize, false, self.sn.cfg.timing.equal_stops);
            let riding_s = f64::from(arrival) - f64::from(section.prior_arrival);
            if riding_s < 0. {
                return Err(invalid("non-monotone assignment continuation"));
            }
            seconds -= riding_s;
            out.push(FrequencyRide {
                pattern,
                sample_trip,
                board_pos: 0,
                alight_pos: to,
                first: false,
                stay_seated: true,
                alights: at_exit.is_none(),
                riding_s,
                passengers,
            });
            at_exit.get_or_insert(p.stops[to as usize]);
            index = section.parent;
            let parent = if index == END {
                line.pattern
            } else {
                line.sections[index as usize].vehicle.0
            };
            to = patterns[parent as usize].stops.len() as u32 - 1;
        }
        if out.len() >= MAX_RIDES {
            return Err(invalid("frequency assignment exceeds the ride limit"));
        }
        out.push(FrequencyRide {
            pattern: line.pattern,
            sample_trip: line.trip,
            board_pos: ride.from,
            alight_pos: to,
            first,
            stay_seated: false,
            alights: at_exit.is_none(),
            riding_s: seconds,
            passengers,
        });
        Ok(at_exit.unwrap_or(patterns[line.pattern as usize].stops[to as usize]))
    }
}
