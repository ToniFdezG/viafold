// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Resolve vehicle capacities once per occupied run. Rule keys borrow
//! the request and validation scans only the identifiers it needs.
mod types;
use crate::{
    CancelToken, checkpoint,
    kernel::{TransitLayer, TransitMode, Vehicle},
};
use std::collections::{HashMap, HashSet};
pub use types::*;

type Key<'a> = (&'a str, &'a str);
type Directions = [Option<f64>; 3];

pub(super) struct Capacities<'a> {
    default: Option<f64>,
    modes: HashMap<TransitMode, f64>,
    routes: HashMap<Key<'a>, Directions>,
    trips: HashMap<Key<'a>, f64>,
}

fn valid(value: f64) -> Result<f64, String> {
    if value > 0. && value.is_finite() {
        Ok(value)
    } else {
        Err("capacity must be finite and positive".into())
    }
}

fn key<'a>(feed: &'a str, id: &'a str) -> Result<Key<'a>, String> {
    if feed.trim().is_empty() || id.trim().is_empty() {
        Err("capacity requires a feed and a local identifier".into())
    } else {
        Ok((feed, id))
    }
}

/// Confirm all scoped IDs against the unprojected timetable. Do not copy
/// the network's inventory into the request or require service today.
fn known<'a, 'b, T>(
    keys: &HashMap<Key<'a>, T>,
    inventory: impl Iterator<Item = Key<'b>>,
    cancel: &CancelToken,
) -> Result<(), String> {
    if keys.is_empty() {
        return Ok(());
    }
    let mut missing: HashSet<_> = keys.keys().copied().collect();
    for (i, id) in inventory.enumerate() {
        if i.is_multiple_of(1024) {
            checkpoint(cancel)?;
        }
        missing.remove(&id);
        if missing.is_empty() {
            return Ok(());
        }
    }
    Err("unknown feed, route or trip in capacity rules".into())
}

impl<'a> Capacities<'a> {
    pub(super) fn new(
        plan: &'a VehicleCapacity,
        layer: &TransitLayer,
        cancel: &CancelToken,
    ) -> Result<Self, String> {
        if plan.default.is_none() && plan.rules.is_empty() {
            return Err("capacity requires a default or at least one rule".into());
        }
        if plan.rules.len() > 4096 {
            return Err("capacity accepts at most 4096 rules".into());
        }
        let mut table = Self {
            default: plan.default.map(valid).transpose()?,
            modes: HashMap::new(),
            routes: HashMap::new(),
            trips: HashMap::new(),
        };
        for rule in &plan.rules {
            let previous = match rule {
                CapacityRule::Mode { mode, capacity } => {
                    let mode = TransitMode::from_name(mode).ok_or("unknown capacity mode")?;
                    table.modes.insert(mode, valid(*capacity)?)
                }
                CapacityRule::Trip {
                    feed,
                    trip,
                    capacity,
                } => table.trips.insert(key(feed, trip)?, valid(*capacity)?),
                CapacityRule::Route {
                    feed,
                    route,
                    direction,
                    capacity,
                } => {
                    let slot = match direction {
                        None => 0,
                        Some(0) => 1,
                        Some(1) => 2,
                        _ => return Err("capacity direction must be 0 or 1".into()),
                    };
                    table.routes.entry(key(feed, route)?).or_default()[slot]
                        .replace(valid(*capacity)?)
                }
            };
            if previous.is_some() {
                return Err("duplicate capacity rule".into());
            }
        }
        known(&table.routes, layer.route_keys(), cancel)?;
        known(&table.trips, layer.trip_keys(), cancel)?;
        Ok(table)
    }

    pub(super) fn resolve(&self, feed: &str, run: &Vehicle<'_>) -> Option<f64> {
        if let Some(&v) = self.trips.get(&(feed, run.id())) {
            return Some(v);
        }
        if let Some(d) = self.routes.get(&(feed, run.route())) {
            let specific = match run.direction() {
                Some(0) => d[1],
                Some(1) => d[2],
                _ => None,
            };
            if let Some(v) = specific.or(d[0]) {
                return Some(v);
            }
        }
        run.mode()
            .and_then(|mode| self.modes.get(&mode).copied())
            .or(self.default)
    }
}

impl Occupancy {
    pub(super) fn new(load: f64, capacity: Option<f64>, pooled: bool) -> Result<Self, String> {
        let known = capacity.filter(|_| !pooled);
        let load_factor = known.map(|n| load / n);
        if load_factor.is_some_and(|x| !x.is_finite()) {
            return Err("vehicle load factor exceeds numeric limits".into());
        }
        Ok(Self {
            capacity,
            load_factor,
            excess: known.map(|n| (load - n).max(0.)),
        })
    }
}

impl Crowding {
    /// Each constant-load range contributes one count per occupied hop.
    pub(super) fn add(&mut self, value: Occupancy, pooled: bool, hops: u32) {
        let n = u64::from(hops);
        if pooled {
            self.pooled += n;
        } else if let Some(factor) = value.load_factor {
            self.assessed += n;
            if value.excess.is_some_and(|x| x > 0.) {
                self.over_capacity += n;
            }
            self.peak_load_factor =
                Some(self.peak_load_factor.map_or(factor, |old| old.max(factor)));
        } else {
            self.missing_capacity += n;
        }
    }
}
