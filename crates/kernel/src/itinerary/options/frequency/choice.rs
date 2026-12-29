//! Choose a first-arriving line from a sorted set of possible boardings.
//! Counts can be fractional. A waiting strategy never identifies a run.

use super::{invalid, ExpectedTime, Result, MAX_CHOICES};
use std::cmp::Ordering;

pub(super) const END: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub cost: ExpectedTime,
    pub group: u32,
}

impl Plan {
    pub fn walk(seconds: i32) -> Self {
        Self {
            cost: ExpectedTime {
                walking_s: f64::from(seconds),
                ..Default::default()
            },
            group: END,
        }
    }

    pub fn approach(mut self, walk: i32, ready: i32) -> Self {
        self.cost.walking_s += f64::from(walk);
        self.cost.waiting_s += f64::from(ready - walk);
        self
    }
}

impl ExpectedTime {
    fn accumulate(&mut self, other: Self, weight: f64) {
        self.walking_s += other.walking_s * weight;
        self.riding_s += other.riding_s * weight;
        self.waiting_s += other.waiting_s * weight;
        self.boardings += other.boardings * weight;
    }

    pub(super) fn rank(&self, rhs: &Self) -> Ordering {
        self.total_s()
            .total_cmp(&rhs.total_s())
            .then(self.boardings.total_cmp(&rhs.boardings))
            .then(self.walking_s.total_cmp(&rhs.walking_s))
    }
}

/// One ride and the waiting strategy at its end. END means walk out.
/// Consecutive stops with the same ID remain separate positions.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ride {
    pub line: u32,
    pub from: u32,
    pub to: u32,
    /// Terminal section, or END for an exit on the original line.
    pub section: u32,
    pub next: u32,
    pub seconds: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Boarding {
    pub at: u32,
    pub ride: Ride,
    pub count: f64,
    pub cost: ExpectedTime,
}

impl Boarding {
    pub fn order(a: &Self, b: &Self) -> Ordering {
        a.at.cmp(&b.at)
            .then_with(|| a.cost.rank(&b.cost))
            .then(a.ride.line.cmp(&b.ride.line))
            .then(a.ride.from.cmp(&b.ride.from))
    }
}

/// Sorted by time after boarding. The first excluded line cannot lower
/// the mean including the wait. Every later line costs at least as much.
/// A threshold restricts entry to vehicles the passenger can already board.
#[derive(Clone, Copy)]
pub(super) struct Choice {
    pub cost: ExpectedTime,
    count: f64,
    last: usize,
    threshold: i32,
}

impl Choice {
    pub fn select(row: &[Boarding], delay: f64, ready: &[i32], threshold: i32) -> Option<Self> {
        let mut sum = ExpectedTime {
            waiting_s: delay,
            ..Default::default()
        };
        let mut count = 0.;
        let mut last = 0;
        for (i, b) in row.iter().enumerate() {
            if !ready.is_empty() && ready[i] > threshold {
                continue;
            }
            if count > 0. && b.cost.total_s() * count >= sum.total_s() {
                break;
            }
            sum.accumulate(b.cost, b.count);
            count += b.count;
            last = i;
        }
        if count == 0. {
            return None;
        }
        let mut cost = ExpectedTime::default();
        cost.accumulate(sum, 1. / count);
        // Every selected alternative uses at least one ride. A rounded
        // reciprocal must never create a negative transfer count.
        cost.boardings = cost.boardings.max(1.);
        Some(Self {
            cost,
            count,
            last,
            threshold,
        })
    }
}

#[derive(Default)]
pub(super) struct Strategies {
    pub groups: Vec<Group>,
    pub rides: Vec<Ride>,
}

pub(super) struct Group {
    pub end: u32,
    pub count: f64,
}

impl Strategies {
    pub fn keep(&mut self, row: &[Boarding], ready: &[i32], c: Choice) -> Result<Plan> {
        let group = self.groups.len() as u32;
        for (i, b) in row[..=c.last].iter().enumerate() {
            if !ready.is_empty() && ready[i] > c.threshold {
                continue;
            }
            if self.rides.len() >= MAX_CHOICES {
                return Err(invalid(
                    "frequency assignment exceeds the strategy size limit",
                ));
            }
            debug_assert!(b.ride.next == END || b.ride.next < group);
            self.rides.push(b.ride);
        }
        self.groups.push(Group {
            end: self.rides.len() as u32,
            count: c.count,
        });
        Ok(Plan {
            cost: c.cost,
            group,
        })
    }

    pub fn rides(&self, g: usize) -> &[Ride] {
        let start = if g == 0 { 0 } else { self.groups[g - 1].end };
        &self.rides[start as usize..self.groups[g].end as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(index: u32, count: f64, seconds: f64) -> Boarding {
        Boarding {
            at: 0,
            ride: Ride {
                line: index,
                from: 0,
                to: 1,
                section: END,
                next: END,
                seconds,
            },
            count,
            cost: ExpectedTime {
                riding_s: seconds,
                boardings: 1.,
                ..Default::default()
            },
        }
    }

    #[test]
    fn first_arrival_matches_every_nonempty_subset_including_restrictions() {
        let mut seed = 92u32;
        let mut draw = |bound| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % bound
        };
        for n in 1..=8 {
            for _ in 0..48 {
                let mut row: Vec<_> = (0..n)
                    .map(|i| line(i, f64::from(draw(12) + 1) / 4., f64::from(draw(16)) * 50.))
                    .collect();
                row.sort_unstable_by(Boarding::order);
                let ready: Vec<_> = (0..n)
                    .map(|_| [0, 60, 120, i32::MAX][draw(4) as usize])
                    .collect();
                for delay in [300., 600.] {
                    let mut best = f64::INFINITY;
                    for subset in 1..1 << n {
                        let (mut count, mut cost, mut start) = (0., delay, 0);
                        for (i, b) in row.iter().enumerate() {
                            if subset & (1 << i) != 0 {
                                count += b.count;
                                cost += b.count * b.ride.seconds;
                                start = start.max(ready[i]);
                            }
                        }
                        if start != i32::MAX {
                            best = best.min(cost / count + f64::from(start));
                        }
                    }
                    let mut got = f64::INFINITY;
                    for threshold in [0, 60, 120] {
                        if let Some(c) = Choice::select(&row, delay, &ready, threshold) {
                            got = got.min(c.cost.total_s() + f64::from(threshold));
                        }
                    }
                    assert!(best == got || (best - got).abs() < 1e-8);
                }
            }
        }
    }

    #[test]
    fn slower_or_redundant_lines_receive_no_passengers() {
        let row = [
            line(0, 1., 100.),
            line(1, 2., 160.),
            line(2, 1., 240.),
            line(3, 10., 260.),
        ];
        let c = Choice::select(&row, 300., &[], 0).unwrap();
        assert_eq!(c.cost.riding_s, 140.);
        assert_eq!(c.cost.waiting_s, 100.);
        let mut saved = Strategies::default();
        let p = saved.keep(&row, &[], c).unwrap();
        assert_eq!(saved.rides(p.group as usize).len(), 2);
    }
}
