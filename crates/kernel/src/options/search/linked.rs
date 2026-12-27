//! Board a dated through service. A later departure may be the only trip
//! that continues, even when the ordinary scan of its pattern is FIFO.
use super::{Ctx, Label, Search, Step, StopLeg};

impl Search {
    pub(super) fn scan_linked(&mut self, ctx: &Ctx, p: u32, round: u32, egress: &[StopLeg]) {
        let net = ctx.net;
        let pat = &net.layer.patterns[p as usize];
        let timing = &net.cfg.timing;
        for t in net.links.starts(p) {
            let last = pat.stops.len() - 1;
            let trip = &pat.trips[t as usize];
            let end = trip.clock(last, false, timing.equal_stops);
            if end >= ctx.horizon || (!timing.allow_estimates && !trip.published(last, false)) {
                continue;
            }
            // Every boarding of this vehicle has identical downstream
            // clocks. Only walking can improve, unless fares depend on
            // prior boardings or on the exact boarding time.
            let mut best = None;
            for pos in 0..last {
                if !pat.pickups[pos] || (!timing.allow_estimates && !trip.published(pos, true)) {
                    continue;
                }
                let board_time = trip.clock(pos, true, timing.equal_stops);
                if board_time > end {
                    continue;
                }
                for m in self.marked_range(pat.stops[pos]) {
                    let id = self.marked_sorted[m];
                    let from = self.arena[id as usize];
                    if !from.alive
                        || from.rides + 1 != round
                        || ctx
                            .ready(&from, &self.arena, p, Some(t))
                            .is_none_or(|bound| board_time <= bound)
                    {
                        continue;
                    }
                    let label = Label {
                        time: end,
                        walk: from.walk,
                        rides: round,
                        fare: net.fare.as_ref().map_or(from.fare, |model| {
                            model.step(&from.fare, p as i32, board_time)
                        }),
                        stop: pat.stops[last],
                        back: id,
                        alive: false,
                        step: Step::Ride {
                            pattern: p,
                            trip: t,
                            board_pos: pos as u32,
                            alight_pos: last as u32,
                            board_time,
                            expected: false,
                        },
                    };
                    if net.track_fare() {
                        self.continue_onboard(ctx, label, egress);
                    } else {
                        let key = (from.walk, board_time, pos, id);
                        if best.as_ref().is_none_or(|&(old, _)| key < old) {
                            best = Some((key, label));
                        }
                    }
                }
            }
            if let Some((_, label)) = best {
                self.continue_onboard(ctx, label, egress);
            }
        }
    }

    /// Retain the intermediate terminal for path recovery only. It never
    /// enters the off-vehicle Pareto bag and cannot authorize a transfer.
    fn continue_onboard(&mut self, ctx: &Ctx, source: Label, egress: &[StopLeg]) {
        let Step::Ride { pattern, trip, .. } = source.step else {
            unreachable!()
        };
        let links = &ctx.net.links;
        let timing = &ctx.net.cfg.timing;
        let id = self.arena.len() as u32;
        self.arena.push(source);
        links.walk((pattern, trip), id, |(p, t), parent| {
            let pat = &ctx.net.layer.patterns[p as usize];
            let trip = &pat.trips[t as usize];
            let board_time = trip.clock(0, true, timing.equal_stops);
            if board_time < self.arena[parent as usize].time
                || board_time >= ctx.horizon
                || (!timing.allow_estimates && !trip.published(0, true))
            {
                return None;
            }
            let mut next = None;
            for (j, &stop) in pat.stops.iter().enumerate().skip(1) {
                let time = trip.clock(j, false, timing.equal_stops);
                if time < board_time
                    || time >= ctx.horizon
                    || (!timing.allow_estimates && !trip.published(j, false))
                {
                    continue;
                }
                let label = Label {
                    time,
                    stop,
                    back: parent,
                    step: Step::Ride {
                        pattern: p,
                        trip: t,
                        board_pos: 0,
                        alight_pos: j as u32,
                        board_time,
                        expected: false,
                    },
                    ..source
                };
                if pat.dropoffs[j] {
                    self.insert(
                        ctx,
                        Label {
                            alive: true,
                            ..label
                        },
                        egress,
                    );
                }
                if j + 1 == pat.stops.len() && links.continues((p, t)) {
                    next = Some(self.arena.len() as u32);
                    self.arena.push(label);
                }
            }
            next
        });
    }
}
