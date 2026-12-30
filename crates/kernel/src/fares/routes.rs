// Route matching adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Resolve GTFS namespaces once while preparing the fare table.
//! The search itself compares only the resulting row numbers.
use super::FarePerRoute;
use crate::{CancelToken, RouteError, TransitLayer};
use std::collections::{HashMap, HashSet};

fn valid_feed(id: &str) -> bool {
    !id.trim().is_empty() && !id.contains(':')
}

fn declared_feeds(layer: &TransitLayer) -> Result<HashSet<&str>, RouteError> {
    let ids = layer.feed_ids();
    let mut feeds = HashSet::with_capacity(ids.len());
    for id in ids {
        if !valid_feed(id) || !feeds.insert(id.as_str()) {
            return Err(RouteError::Invalid(
                "scoped fares need distinct nonempty feed IDs without colons".into(),
            ));
        }
    }
    Ok(feeds)
}

/// The builder emits one row per route in graph order. Keep the legacy
/// keys for unique pairs, including on a network with several feeds.
pub(super) fn scope_collisions(
    layer: &TransitLayer,
    rows: &mut [FarePerRoute],
) -> Result<(), RouteError> {
    if layer.feed_ids().len() < 2 {
        return Ok(());
    }
    let mut seen = HashMap::with_capacity(rows.len());
    let mut repeated = vec![false; rows.len()];
    for (i, route) in layer.routes.iter().enumerate() {
        let key = (route.agency_id.as_deref(), route.route_id.as_str());
        if let Some(previous) = seen.insert(key, i) {
            repeated[previous] = true;
            repeated[i] = true;
        }
    }
    if !repeated.contains(&true) {
        return Ok(());
    }
    drop(seen);
    let feeds = declared_feeds(layer)?;
    let ambiguous =
        || RouteError::Invalid("cannot identify the feed of a repeated fare route".into());
    for (pattern, &i) in layer.patterns.iter().zip(&layer.pattern_route) {
        let i = i as usize;
        if !repeated[i] {
            continue;
        }
        let (feed, _) = layer.route_key(pattern).ok_or_else(ambiguous)?;
        match rows[i].feed_id.as_deref() {
            Some(id) if id == feed => {}
            None if feeds.contains(feed) => rows[i].feed_id = Some(feed.to_owned()),
            _ => return Err(ambiguous()),
        }
    }
    if rows
        .iter()
        .zip(repeated)
        .any(|(row, needs_id)| needs_id && row.feed_id.is_none())
    {
        return Err(ambiguous());
    }
    Ok(())
}

type Pair<'a> = (&'a str, &'a str);

/// A pair has either one shared price or one price per selected feed.
/// Store borrowed keys only during validation and pattern preparation.
pub(super) struct RouteRules<'a> {
    shared: HashMap<Pair<'a>, u32>,
    scoped: HashMap<(&'a str, Pair<'a>), u32>,
}

impl<'a> RouteRules<'a> {
    pub(super) fn build(
        rows: &'a [FarePerRoute],
        n: usize,
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        let mut shared = HashMap::with_capacity(rows.len() - n);
        let mut scoped = HashMap::with_capacity(n);
        for (i, row) in rows.iter().enumerate() {
            cancel.check_every(i, 256)?;
            let error = |why: &str| {
                RouteError::Invalid(format!(
                    "fare_structure$fares_per_route row {}: {why}",
                    i + 1
                ))
            };
            let agency = row
                .agency_id
                .as_deref()
                .ok_or_else(|| error("agency_id is missing"))?;
            let route = row
                .route_id
                .as_deref()
                .ok_or_else(|| error("route_id is missing"))?;
            let pair = (agency, route);
            let index = u32::try_from(i).map_err(|_| error("too many rows"))?;
            let previous = match row.feed_id.as_deref() {
                None => shared.insert(pair, index),
                Some(id) if valid_feed(id) => scoped.insert((id, pair), index),
                Some(_) => return Err(error("feed_id must be nonempty and contain no colon")),
            };
            if previous.is_some() {
                return Err(error("duplicate agency and route in the same scope"));
            }
        }
        if !shared.is_empty() {
            for (i, (_, pair)) in scoped.keys().enumerate() {
                cancel.check_every(i, 256)?;
                if shared.contains_key(pair) {
                    return Err(RouteError::Invalid(
                        "fare_structure$fares_per_route mixes shared and scoped prices for one route".into()
                    ));
                }
            }
        }
        Ok(Self { shared, scoped })
    }

    pub(super) fn check_feeds(
        &self,
        layer: &TransitLayer,
        cancel: &CancelToken,
    ) -> Result<(), RouteError> {
        if !self.scoped.is_empty() {
            let feeds = declared_feeds(layer)?;
            for (i, (id, _)) in self.scoped.keys().enumerate() {
                cancel.check_every(i, 256)?;
                if !feeds.contains(id) {
                    return Err(RouteError::Invalid(
                        "fare_structure$fares_per_route names an unknown feed_id".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn row(&self, layer: &TransitLayer, pattern: usize) -> Result<u32, RouteError> {
        let route = &layer.routes[layer.pattern_route[pattern] as usize];
        if let Some(agency) = route.agency_id.as_deref() {
            let pair = (agency, route.route_id.as_str());
            if let Some(&row) = self.shared.get(&pair) {
                return Ok(row);
            }
            if let Some((id, _)) = layer.route_key(&layer.patterns[pattern]) {
                if let Some(&row) = self.scoped.get(&(id, pair)) {
                    return Ok(row);
                }
            }
        }
        Err(RouteError::Invalid(format!(
            "fare_structure$fares_per_route has no row for agency_id {:?} and route_id {:?} in this feed",
            route.agency_id.as_deref().unwrap_or("NA"),
            route.route_id,
        )))
    }
}
