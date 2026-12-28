//! Connected components of inferred terminals, scoped to one route.
//! The distance index streams qualifying pairs instead of retaining a
//! quadratic list for dense stations.
use super::{Result, Series};
use crate::location::distance::visit_pairs;
use crate::{CancelToken, TransitLayer};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let grandparent = parent[parent[i as usize] as usize];
        parent[i as usize] = grandparent;
        i = grandparent;
    }
    i
}

pub(super) fn groups(
    layer: &TransitLayer,
    runs: &[Series],
    radius: f64,
    cancel: &CancelToken,
) -> Result<HashMap<(u32, u32), u32>> {
    let mut result = HashMap::new();
    if radius == 0. {
        return Ok(result);
    }
    let mut stops = BTreeMap::<u32, BTreeSet<u32>>::new();
    for s in runs {
        let p = &layer.patterns[s.pattern as usize];
        let trip = &p.trips[s.trip as usize];
        if !trip.is_frequency() && trip.block_id.as_ref().is_some_and(|id| !id.is_empty()) {
            continue;
        }
        let group = stops
            .entry(layer.pattern_route[s.pattern as usize])
            .or_default();
        group.extend(p.stops.first().copied());
        group.extend(p.stops.last().copied());
    }
    for (r, stops) in stops {
        cancel.check()?;
        let ids = stops.into_iter().collect::<Vec<_>>();
        let mut parent = (0..ids.len() as u32).collect::<Vec<_>>();
        let points = ids
            .iter()
            .map(|&s| (layer.stop_lon[s as usize], layer.stop_lat[s as usize]))
            .collect::<Vec<_>>();
        visit_pairs(&points, &points, radius, cancel, |i, j, _| {
            if j > i {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a.max(b) as usize] = a.min(b);
            }
        })?;
        for (i, &id) in ids.iter().enumerate() {
            let cluster = ids[root(&mut parent, i as u32) as usize];
            if cluster != id {
                result.insert((r, id), cluster);
            }
        }
    }
    Ok(result)
}
