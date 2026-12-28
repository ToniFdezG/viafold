//! Finalize one pattern at a time. Stop names and shape tables for
//! unused lines never enter an assignment report.
use super::*;
use crate::kernel::PatternDistances;

fn distance(lengths: &Option<Vec<f64>>, i: u32) -> Option<f64> {
    let d = lengths.as_deref()?;
    let i = i as usize;
    Some(d[i + 1] - d[i])
}

fn accumulate(sum: &mut Option<f64>, delta: Option<f64>) -> Result<(), String> {
    match (sum.as_mut(), delta) {
        (Some(slot), Some(v)) => add(slot, v)?,
        _ => *sum = None,
    }
    Ok(())
}

impl<'a> Tally<'a> {
    pub(in crate::assignment) fn finish(
        mut self,
        capacities: Option<&capacity::Capacities<'_>>,
        cancel: &CancelToken,
        mut emit: impl FnMut(AssignmentRow<'a>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut reader = PatternDistances::default();
        for ((pattern, direction), entry) in self.patterns {
            let v = get_trip(self.network, pattern, entry.sample_trip)?;
            let (feed, _) = stop(call(&v, 0, false)?.stop)?;
            let route = v.route();
            let line = self
                .lines
                .get_mut(&(feed, route, direction))
                .ok_or("missing loaded line")?;
            let (service_date, _) = self.network.source(self.date, pattern);
            let d = reader.metres(self.network, pattern);
            let segment = |position, load| -> Result<SegmentLoad<'a>, String> {
                let (_, from) = stop(call(&v, position, false)?.stop)?;
                let (_, to) = stop(call(&v, position + 1, false)?.stop)?;
                Ok(SegmentLoad {
                    feed,
                    route,
                    direction,
                    service_date,
                    pattern,
                    position,
                    from,
                    to,
                    load,
                    distance_m: distance(&d, position),
                })
            };
            entry.flow.visit(|pos, load| {
                let s = segment(pos, load)?;
                accumulate(&mut line.metres, s.distance_m.map(|m| m * load))?;
                if line.peak.as_ref().is_none_or(|old| load > old.load) {
                    line.peak = Some(s.clone());
                }
                emit(AssignmentRow::Segment(s))
            })?;
            for ((schedule, start_s), flow) in entry.runs {
                checkpoint(cancel)?;
                let run = get_trip(self.network, pattern, schedule)?;
                let trip = (!run.id().is_empty()).then_some(run.id());
                let pooled = start_s.is_none();
                let capacity = capacities.and_then(|table| table.resolve(feed, &run));
                let first = self
                    .by_trip
                    .then(|| call(&run, 0, self.equal_stops))
                    .transpose()?;
                flow.ranges(|from, to, load| {
                    let occupancy = if let Some(total) = &mut self.summary.crowding {
                        let value = Occupancy::new(load, capacity, pooled)?;
                        line.crowding.add(value, pooled, to - from);
                        total.add(value, pooled, to - from);
                        Some(value)
                    } else {
                        None
                    };
                    let Some(first) = &first else {
                        return Ok(());
                    };
                    for pos in from..to {
                        let a = call(&run, pos, self.equal_stops)?;
                        let b = call(&run, pos + 1, false)?;
                        let departure_s = start_s
                            .map(|start| {
                                i32::try_from(
                                    i64::from(start) + i64::from(a.departure_s)
                                        - i64::from(first.departure_s),
                                )
                                .map_err(|_| "invalid segment departure")
                            })
                            .transpose()?;
                        emit(AssignmentRow::Trip(TripLoad {
                            segment: segment(pos, load)?,
                            trip,
                            schedule,
                            from_sequence: a.stop_sequence,
                            to_sequence: b.stop_sequence,
                            start_s,
                            departure_s,
                            expected: pooled,
                            occupancy,
                        }))?;
                    }
                    Ok(())
                })?;
            }
        }
        for row in self.stops.into_values() {
            emit(AssignmentRow::Stop(row))?;
        }
        for ((feed, route, direction), line) in self.lines {
            let passenger_km = line.metres.map(|m| m / 1000.);
            accumulate(&mut self.summary.passenger_km, passenger_km)?;
            emit(AssignmentRow::Route(RouteLoad {
                feed,
                route,
                direction,
                passenger_km,
                boardings: line.boardings,
                continuations: line.continuations,
                passenger_hours: line.travel_s / 3600.,
                crowding: capacities.map(|_| line.crowding),
                peak: line.peak.ok_or("missing peak on a loaded line")?,
            }))?;
        }
        emit(AssignmentRow::Summary(self.summary))
    }
}
