//! Build the line rates and mean running times for one demand window.
//! Stop sequences and permissions remain in the read-only timetable.

use super::choice::END;
use super::{invalid, Result, MAX_CALLS};
use crate::options::search::Network;
use crate::transit::layer::{FrequencyEntry, TripSchedule};
use crate::transit::links::Vehicle;
use crate::CancelToken;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Time {
    /// Time from the previous departure to arrival here.
    pub run: f64,
    /// Time between arrival and departure here.
    pub dwell: f64,
}

pub(super) struct Line {
    pub pattern: u32,
    pub trip: u32,
    pub departures: f64,
    pub times: Box<[Time]>,
    pub sections: Box<[Section]>,
}

/// One scheduled continuation. The parent index identifies a unique
/// path from the boarding. The dated terminal clock is the same at a
/// merge regardless of the incoming branch, so one parent suffices.
pub(super) struct Section {
    pub vehicle: Vehicle,
    pub parent: u32,
    pub prior_arrival: i32,
}

fn sections(
    sn: &Network,
    vehicle: Vehicle,
    calls: &mut usize,
    cancel: &CancelToken,
) -> Result<Box<[Section]>> {
    let terminal = |(p, t): Vehicle| {
        let pattern = &sn.layer.patterns[p as usize];
        pattern.trips[t as usize].clock(pattern.stops.len() - 1, false, sn.cfg.timing.equal_stops)
    };
    let mut list = Vec::new();
    sn.links.try_walk(
        vehicle,
        (END, terminal(vehicle)),
        |v, (parent, prior_arrival)| {
            cancel.check()?;
            let n = sn.layer.patterns[v.0 as usize].stops.len();
            if n > MAX_CALLS - *calls {
                return Err(invalid(
                    "frequency assignment exceeds the active call limit",
                ));
            }
            *calls += n;
            let index = list.len() as u32;
            list.push(Section {
                vehicle: v,
                parent,
                prior_arrival,
            });
            Ok(Some((index, terminal(v))))
        },
    )?;
    Ok(list.into_boxed_slice())
}

fn period(f: &FrequencyEntry, lo: i32, hi: i32) -> f64 {
    let a = lo.max(f.start);
    let b = hi.min(f.end);
    if b <= a {
        return 0.;
    }
    if !f.exact {
        return f64::from(b - a) / f64::from(f.headway);
    }
    // Count exact starts by rank, without expanding an arithmetic series.
    let before = |clock| {
        let span = i64::from(clock) - i64::from(f.start);
        (span + i64::from(f.headway) - 1) / i64::from(f.headway)
    };
    (before(b) - before(a)) as f64
}

fn departures(t: &TripSchedule, lo: i32, hi: i32, cancel: &CancelToken) -> Result<f64> {
    if !t.is_frequency() {
        return Ok(f64::from((lo..hi).contains(&t.departures()[0])));
    }
    let mut weight = 0.;
    for (i, f) in t.frequencies.iter().enumerate() {
        if i % 1024 == 0 {
            cancel.check()?;
        }
        if f.headway <= 0 || f.start >= f.end {
            return Err(invalid("invalid assignment frequency period"));
        }
        weight += period(f, lo, hi);
    }
    Ok(weight)
}

impl Line {
    fn include(
        &mut self,
        t: &TripSchedule,
        weight: f64,
        equal: bool,
        cancel: &CancelToken,
    ) -> Result<()> {
        self.departures += weight;
        let mut previous = t.clock(0, true, equal);
        for (i, time) in self.times.iter_mut().enumerate().skip(1) {
            if i % 1024 == 0 {
                cancel.check()?;
            }
            let arrival = t.clock(i, false, equal);
            let departure = t.clock(i, true, equal);
            if arrival < previous || departure < arrival {
                return Err(invalid("non-monotone assignment schedule"));
            }
            time.run += (f64::from(arrival) - f64::from(previous)) * weight;
            time.dwell += (f64::from(departure) - f64::from(arrival)) * weight;
            previous = departure;
        }
        Ok(())
    }
}

/// Each active pattern and direction forms a line. Trip-specific transfer
/// selectors require distinct lines so one departure cannot grant another
/// its permissions. Each in-band boarding with a through
/// service carries its own dated continuation tree, even beyond the band.
pub(super) fn lines(sn: &Network, lo: i32, hi: i32, cancel: &CancelToken) -> Result<Vec<Line>> {
    let mut lines: Vec<Line> = Vec::new();
    let mut calls = 0;
    for (p, run) in sn.runs.iter().enumerate() {
        let Some(run) = run else { continue };
        cancel.check()?;
        let pat = &sn.layer.patterns[p];
        if pat.stops.len() < 2 {
            continue;
        }
        let separate = sn.layer.changes.needs_all_trips(&pat.stops);
        let mut groups = [None; 3];
        for (j, &i) in run.sched.iter().chain(&run.freq).enumerate() {
            if j % 1024 == 0 {
                cancel.check()?;
            }
            let trip = &pat.trips[i as usize];
            let weight = departures(trip, lo, hi, cancel)?;
            if weight == 0. {
                continue;
            }
            let v = (p as u32, i);
            let linked = sn.links.continues(v);
            let dir = match trip.direction_id {
                Some(d @ 0..=1) => usize::from(d),
                None => 2,
                _ => return Err(invalid("invalid assignment direction")),
            };
            let slot = &mut groups[dir];
            let idx = match *slot {
                Some(index) if !separate && !linked => index,
                _ => {
                    if pat.stops.len() > MAX_CALLS - calls {
                        return Err(invalid(
                            "frequency assignment exceeds the active call limit",
                        ));
                    }
                    calls += pat.stops.len();
                    if !separate && !linked {
                        *slot = Some(lines.len());
                    }
                    lines.push(Line {
                        pattern: p as u32,
                        trip: i,
                        departures: 0.,
                        sections: if linked {
                            sections(sn, v, &mut calls, cancel)?
                        } else {
                            Box::default()
                        },
                        times: vec![Time::default(); pat.stops.len()].into_boxed_slice(),
                    });
                    lines.len() - 1
                }
            };
            lines[idx].include(trip, weight, sn.cfg.timing.equal_stops, cancel)?;
        }
    }
    for line in &mut lines {
        for t in &mut line.times {
            t.run /= line.departures;
            t.dwell /= line.departures;
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_runs_match_expansion_and_headways_use_fractional_overlap() {
        for start in [-340, 0, 412, 86_800] {
            for step in [1, 23, 100, 1000] {
                let mut f = FrequencyEntry {
                    start,
                    end: start + 702,
                    headway: step,
                    exact: true,
                };
                for a in [-400, 0, 1, 23, 324, 700, 702, 912] {
                    let lo = a + start;
                    for hi in [lo + 1, lo + 300, lo + 999] {
                        let count = (start..f.end)
                            .step_by(step as usize)
                            .filter(|t| (lo..hi).contains(t))
                            .count();
                        assert_eq!(period(&f, lo, hi), count as f64);
                        f.exact = false;
                        let seconds = (lo..hi).filter(|t| (start..f.end).contains(t)).count();
                        assert_eq!(period(&f, lo, hi), seconds as f64 / f64::from(step));
                        f.exact = true;
                    }
                }
            }
        }
    }
}
