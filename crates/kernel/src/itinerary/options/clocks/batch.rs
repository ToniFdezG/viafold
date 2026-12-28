//! Share time-only transit scans when several pairs have the same
//! origin and departure. Keep the pair solver for deadline
//! probes, singleton pairs and uncertain transfers.
use super::super::workers;
use super::targets::Targets;
use super::{
    clocks, find_split, journey_time, key, Capture, Correction, JourneyOutcome, JourneyWindow,
    Mode, Point, RouteError, Shared, StopPaths, ViaOrders, Worker,
};
use crate::itinerary::geom::off_street_s;

#[derive(Clone, Copy)]
pub(super) enum Windows<'a> {
    Shared(&'a [JourneyWindow]),
    Individual(&'a [JourneyWindow]),
}

impl<'a> Windows<'a> {
    pub(super) fn all(self) -> &'a [JourneyWindow] {
        match self {
            Self::Shared(w) | Self::Individual(w) => w,
        }
    }

    fn at(self, i: usize) -> &'a [JourneyWindow] {
        match self {
            Self::Shared(w) => w,
            Self::Individual(w) => &w[i..=i],
        }
    }
}

/// Index ranges avoid one allocation per origin on sparse inputs.
/// Keep singleton jobs in input order for reuse of reverse bounds.
struct Jobs {
    pairs: Vec<usize>,
    ranges: Vec<std::ops::Range<usize>>,
}

fn groups(origins: &[Point], destinations: &[Point], schedule: Windows<'_>) -> Option<Jobs> {
    let group = |i: usize| {
        let w = schedule.at(i)[0];
        (key(origins[i]), w.start_s, w.deadline_s)
    };
    let mut pairs: Vec<_> = (0..origins.len()).collect();
    pairs.sort_unstable_by_key(|&i| (group(i), i));
    let mut ranges = Vec::new();
    let mut start = 0;
    for chunk in pairs.chunk_by(|&a, &b| group(a) == group(b)) {
        let end = start + chunk.len();
        let mut distinct = chunk
            .iter()
            .filter_map(|&i| (origins[i] != destinations[i]).then_some(destinations[i]));
        let first = distinct.next();
        if distinct.any(|d| Some(d) != first) {
            ranges.push(start..end);
        } else {
            // A diagonal needs no timetable. Keep the more selective
            // single target bounds if only one other point remains.
            ranges.extend((start..end).map(|i| i..i + 1));
        }
        start = end;
    }
    if ranges.len() == pairs.len() {
        return None;
    }
    ranges.sort_unstable_by_key(|r| pairs[r.start]);
    Some(Jobs { pairs, ranges })
}

enum Answer<R> {
    Ready(R),
    Retry(Vec<Correction>),
}

pub(super) fn run<T: Capture + Send, R: Send>(
    sh: &Shared,
    origins: &[Point],
    destinations: &[Point],
    schedule: Windows<'_>,
    finish: impl Fn(Vec<T>) -> R + Sync,
) -> Result<Vec<R>, RouteError> {
    let limit = sh.ip.direct_limit_s(sh.p.timing.direct_walk_s);
    let eligible = origins.len() > 1
        && sh.p.mode == Mode::Walk
        && sh.p.egress_mode == Mode::Walk
        && sh.search_net.is_some()
        && limit < sh.ip.stop_search_limit(Mode::Walk)
        && schedule.all().iter().all(|w| !w.arrive_by);
    let pair = |i, worker: &mut Worker, initial: &[Correction]| {
        clocks(
            sh,
            origins[i],
            destinations[i],
            schedule.at(i),
            worker,
            initial,
        )
        .map(&finish)
    };
    let Some(jobs) = eligible
        .then(|| groups(origins, destinations, schedule))
        .flatten()
    else {
        return workers(sh, origins.len(), |i, w| pair(i, w, &[]));
    };
    if origins
        .iter()
        .chain(destinations)
        .any(|p| !p.0.is_finite() || !p.1.is_finite())
    {
        return Err(RouteError::Invalid("invalid journey endpoint".into()));
    }
    let chunks = workers(sh, jobs.ranges.len(), |j, worker| {
        let indices = &jobs.pairs[jobs.ranges[j].clone()];
        let i = indices[0];
        if indices.len() == 1 {
            return Ok(vec![Answer::Ready(pair(i, worker, &[])?)]);
        }
        let rows = depart(
            sh,
            origins[i],
            destinations,
            indices,
            schedule.at(i),
            worker,
        )?;
        Ok(rows
            .into_iter()
            .map(|row| match row {
                Answer::Ready(row) => Answer::Ready(finish(row)),
                Answer::Retry(changes) => Answer::Retry(changes),
            })
            .collect())
    })?;
    let mut slots: Vec<Option<R>> = (0..origins.len()).map(|_| None).collect();
    let mut pending = Vec::new();
    for (range, chunk) in jobs.ranges.into_iter().zip(chunks) {
        for (&i, result) in jobs.pairs[range].iter().zip(chunk) {
            match result {
                Answer::Ready(row) => slots[i] = Some(row),
                Answer::Retry(changes) => pending.push((i, changes)),
            }
        }
    }
    // Revisit each affected pair with its own tighter bounds. Use the
    // input order so adjacent destinations share reverse work. An
    // earlier window may have recorded a walk that changes a later
    // probe, so always replay the complete window list for this pair.
    if !pending.is_empty() {
        pending.sort_unstable_by_key(|r| r.0);
        let answers = workers(sh, pending.len(), |j, worker| {
            pair(pending[j].0, worker, &pending[j].1)
        })?;
        for ((i, _), answer) in pending.into_iter().zip(answers) {
            slots[i] = Some(answer);
        }
    }
    Ok(slots
        .into_iter()
        .map(|r| r.expect("every pair has a job"))
        .collect())
}

fn depart<T: Capture>(
    sh: &Shared,
    o: Point,
    destinations: &[Point],
    indices: &[usize],
    windows: &[JourneyWindow],
    worker: &mut Worker,
) -> Result<Vec<Answer<Vec<T>>>, RouteError> {
    let planner = sh.planner.as_ref().expect("transit planner");
    let sn = sh.search_net.as_ref().expect("transit search");
    let paths = StopPaths::from_planner(planner, sn, None);
    let Worker {
        splits,
        search,
        endpoints,
    } = worker;
    let cancel = &sh.p.cancel;
    let limit = sh.ip.direct_limit_s(sh.p.timing.direct_walk_s);
    let (mut walk, access) = paths.access(o, splits, &mut ViaOrders::as_stated());
    let mut direct = Vec::with_capacity(indices.len());
    for &i in indices {
        cancel.check()?;
        let d = destinations[i];
        let duration = if d == o {
            walk.origin_split.map(|_| 0)
        } else {
            find_split(sh.net, d.0, d.1, Mode::Walk, splits).and_then(|ds| {
                let mut t = walk.walk_to_split(&ds)?;
                if !sh.ip.walk_intersections {
                    t = t.saturating_add(off_street_s(&ds, sh.ip.req().walk));
                }
                (t <= limit).then_some(t)
            })
        };
        direct.push(duration);
    }
    drop(walk);
    if access.is_empty() {
        return Ok(direct
            .into_iter()
            .map(|d| Answer::Ready(super::street_times(windows, d.map(|t| (t, t)))))
            .collect());
    }
    // A prior singleton may own reverse bounds for an unrelated pair.
    endpoints.last.take();
    if endpoints
        .targets
        .as_ref()
        .is_none_or(|t| !t.matches(indices, destinations))
    {
        endpoints.targets.take();
        endpoints.targets = Some(Targets::prepare(
            sh,
            paths,
            indices,
            destinations,
            &mut endpoints.exits,
            splits,
        )?);
    }
    let bounds = &endpoints.targets.as_ref().expect("group exits").bounds;
    let mut rows: Vec<_> = indices
        .iter()
        .map(|_| Answer::Ready(Vec::with_capacity(windows.len())))
        .collect();
    let relaxed = sn.with_estimates();
    let mut missing = Vec::new();
    let mut street = |from, to| endpoints.transfers.time(planner, from, to);
    for (clock, &w) in windows.iter().enumerate() {
        cancel.check()?;
        let sweep = search.sweep(sn, w.start_s, w.deadline_s, &access, bounds, cancel);
        missing.clear();
        for (slot, &i) in indices.iter().enumerate() {
            cancel.check()?;
            let Answer::Ready(row) = &mut rows[slot] else {
                continue;
            };
            let legs = if o == destinations[i] {
                &[][..]
            } else {
                endpoints.exits.get(paths, destinations[i], splits)?
            };
            if let Some(a) = sweep.fastest(legs, direct[slot]) {
                let mut corrections = sweep.corrections(sn, a, &mut street);
                if !corrections.is_empty() {
                    // Only the first ordinary probe starts from exactly
                    // these table values. Never seed an earlier clock
                    // with a correction from a later or relaxed probe.
                    if clock != 0 {
                        corrections.clear();
                    }
                    rows[slot] = Answer::Retry(corrections);
                    continue;
                }
                let t = journey_time(sn.layer, sweep.search, w.start_s, a);
                row.push(T::selected(t, sweep.search, a));
            } else if relaxed.is_some() && !legs.is_empty() {
                missing.push(slot);
            } else {
                row.push(T::empty(JourneyOutcome::Unreachable));
            }
        }
        if !missing.is_empty() {
            cancel.check()?;
            // Own every strict winner before reusing the label arena.
            let sn = relaxed.as_ref().expect("strict misses");
            let check = search.sweep(sn, w.start_s, w.deadline_s, &access, bounds, cancel);
            for &slot in &missing {
                cancel.check()?;
                let d = destinations[indices[slot]];
                let legs = endpoints.exits.get(paths, d, splits)?;
                let status = if let Some(a) = check.fastest(legs, None) {
                    if !check.corrections(sn, a, &mut street).is_empty() {
                        rows[slot] = Answer::Retry(Vec::new());
                        continue;
                    }
                    JourneyOutcome::EstimatesRequired
                } else {
                    JourneyOutcome::Unreachable
                };
                if let Answer::Ready(row) = &mut rows[slot] {
                    row.push(T::empty(status));
                }
            }
        }
    }
    Ok(rows)
}
