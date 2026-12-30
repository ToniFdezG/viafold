//! A passenger can choose a branch. A physical vehicle cannot take two.
//! Reserve a specific successor only for unambiguous scheduled pairs.
use super::Series;
use crate::transit::links::{Runs, Vehicle};
use crate::transit::matrix::weekday;
use crate::transit::RECORDS_PER_CHECK;
use crate::{CancelToken, RouteError, TransitLayer};
use std::collections::HashMap;

pub(super) fn links(
    layer: &TransitLayer,
    date: u32,
    runs: &[Series],
    cancel: &CancelToken,
) -> Result<HashMap<Vehicle, Vehicle>, RouteError> {
    cancel.check()?;
    if layer.trip_links().0 == 0 {
        return Ok(HashMap::new());
    }
    let mut allowed = vec![false; layer.patterns.len()];
    for (index, s) in runs.iter().enumerate() {
        cancel.check_every(index, RECORDS_PER_CHECK)?;
        allowed[s.pattern as usize] = true;
    }
    let active = layer.active_services(date, weekday(date));
    let pairs = Runs::for_fleet(layer, &allowed, &active, cancel)?;
    let mut sources = HashMap::new();
    let mut targets = HashMap::new();
    for (index, &(from, to)) in pairs.iter().enumerate() {
        cancel.check_every(index, RECORDS_PER_CHECK)?;
        *sources.entry(from).or_insert(0usize) += 1;
        *targets.entry(to).or_insert(0usize) += 1;
    }
    let trip = |(p, t): Vehicle| &layer.patterns[p as usize].trips[t as usize];
    let mut links = HashMap::new();
    for (index, (from, to)) in pairs.into_iter().enumerate() {
        cancel.check_every(index, RECORDS_PER_CHECK)?;
        let (a, b) = (trip(from), trip(to));
        // Explicit block assignment takes precedence. Equal starts of
        // zero-duration trips have no safe order and could form a cycle.
        if sources[&from] == 1
            && targets[&to] == 1
            && a.departures()[0] < b.departures()[0]
            && [a, b]
                .iter()
                .all(|t| layer.block_id(t).is_none_or(str::is_empty))
        {
            links.insert(from, to);
        }
    }
    cancel.check()?;
    Ok(links)
}
