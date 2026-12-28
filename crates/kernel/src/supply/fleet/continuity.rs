//! A passenger can choose a branch. A physical vehicle cannot take two.
//! Reserve a specific successor only for unambiguous scheduled pairs.
use super::Series;
use crate::transit::links::{Runs, Vehicle};
use crate::transit::matrix::weekday;
use crate::TransitLayer;
use std::collections::HashMap;

pub(super) fn links(layer: &TransitLayer, date: u32, runs: &[Series]) -> HashMap<Vehicle, Vehicle> {
    if layer.trip_links().0 == 0 {
        return HashMap::new();
    }
    let mut allowed = vec![false; layer.patterns.len()];
    for s in runs {
        allowed[s.pattern as usize] = true;
    }
    let active = layer.active_services(date, weekday(date));
    let pairs = Runs::for_fleet(layer, &allowed, &active);
    let mut sources = HashMap::new();
    let mut targets = HashMap::new();
    for &(from, to) in &pairs {
        *sources.entry(from).or_insert(0usize) += 1;
        *targets.entry(to).or_insert(0usize) += 1;
    }
    let trip = |(p, t): Vehicle| &layer.patterns[p as usize].trips[t as usize];
    pairs
        .into_iter()
        .filter(|&(from, to)| {
            let (a, b) = (trip(from), trip(to));
            // Explicit block assignment takes precedence. Equal starts of
            // zero-duration trips have no safe order and could form a cycle.
            sources[&from] == 1
                && targets[&to] == 1
                && a.departures()[0] < b.departures()[0]
                && [a, b]
                    .iter()
                    .all(|t| t.block_id.as_deref().is_none_or(str::is_empty))
        })
        .collect()
}
