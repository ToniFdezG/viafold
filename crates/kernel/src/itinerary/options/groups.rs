// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Merge a pair's choices before drawing geometry. Candidate histories
//! belong to the pair. Only their immutable transit layer is shared.
use super::{Path, PathLeg, Shared};
use crate::transit::raptor::route_type_mode;
use crate::{OptionGrouping, TransitLayer, TripOptionsParams};
use std::collections::{btree_map::Entry, BTreeMap};

/// The modes are fixed within one query. A direct trip has no rides.
/// Route identifiers are graph indices, independent of display strings.
#[derive(PartialOrd, Ord, PartialEq, Eq)]
enum Key {
    Direct,
    Transit {
        sequence: Vec<u32>,
        fare: i32,
        transfers: u32,
        walk: i32,
    },
}

/// Lexicographic ranking for the representative at one clock.
#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
pub(super) struct Values {
    pub total: i32,
    /// Cents, or -1 without a fare model.
    pub fare: i32,
    pub transfers: u32,
    pub walk: i32,
}

pub(super) struct Merged {
    pub values: Values,
    pub departure: i32,
    pub departures: Vec<i32>,
    pub totals: Vec<i32>,
    pub description: String,
    pub path: Option<Path>,
}

impl Merged {
    fn record(&mut self, values: Values, departure: i32, path: Option<Path>) {
        // Several paths can represent one route sequence at the same
        // clock. Retain its best duration exactly once.
        if self.departures.last() == Some(&departure) {
            let last = self.totals.last_mut().expect("a total for each clock");
            *last = (*last).min(values.total);
        } else {
            self.departures.push(departure);
            self.totals.push(values.total);
        }
        if (values, departure) < (self.values, self.departure) {
            self.values = values;
            self.departure = departure;
            self.path = path;
        }
    }

    fn legs(&self) -> usize {
        self.path.as_ref().map_or(0, |p| p.legs.len())
    }
}

pub(super) struct Groups<'a> {
    layer: Option<&'a TransitLayer>,
    params: &'a TripOptionsParams,
    choices: BTreeMap<Key, Merged>,
}

impl<'a> Groups<'a> {
    pub fn new(shared: &Shared<'a>) -> Self {
        Self {
            layer: shared.layer,
            params: shared.p,
            choices: BTreeMap::new(),
        }
    }

    fn key(&self, path: &Path, values: Values) -> Key {
        let layer = self.layer.expect("transit path");
        let stops = self.params.grouping == OptionGrouping::Stops;
        let mut sequence = Vec::with_capacity(path.legs.len() * if stops { 3 } else { 1 });
        for leg in &path.legs {
            if let PathLeg::Ride {
                pattern,
                board_pos,
                alight_pos,
                ..
            } = *leg
            {
                sequence.push(layer.pattern_route[pattern as usize]);
                if stops {
                    let pat = &layer.patterns[pattern as usize];
                    sequence.extend([
                        pat.stops[board_pos as usize],
                        pat.stops[alight_pos as usize],
                    ]);
                }
            }
        }
        Key::Transit {
            sequence,
            fare: if stops { values.fare } else { 0 },
            transfers: if stops { values.transfers } else { 0 },
            walk: if stops { values.walk } else { 0 },
        }
    }

    pub fn direct(&mut self, departure: i32, total: i32, walk: i32) {
        let fare = if self.params.fare_structure.is_some() {
            0
        } else {
            -1
        };
        self.add(
            Values {
                total,
                fare,
                transfers: 0,
                walk,
            },
            departure,
            None,
        );
    }

    pub fn add(&mut self, values: Values, departure: i32, path: Option<Path>) {
        let key = path.as_ref().map_or(Key::Direct, |p| self.key(p, values));
        match self.choices.entry(key) {
            Entry::Occupied(mut entry) => entry.get_mut().record(values, departure, path),
            Entry::Vacant(entry) => {
                entry.insert(Merged {
                    values,
                    departure,
                    departures: vec![departure],
                    totals: vec![values.total],
                    description: description(self.layer, self.params, path.as_ref()),
                    path,
                });
            }
        }
    }

    pub fn ranked(self) -> Vec<Merged> {
        let mut list: Vec<_> = self.choices.into_values().collect();
        let rank = |m: &Merged| {
            let legs = if self.params.grouping == OptionGrouping::Stops {
                0
            } else {
                m.legs()
            };
            (legs, m.values, m.departure)
        };
        list.sort_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.description.cmp(&b.description))
        });
        if self.params.max_options > 0 {
            list.truncate(self.params.max_options);
        }
        list
    }
}

/// `WALK > BUS 343 > WALK`.
fn description(layer: Option<&TransitLayer>, p: &TripOptionsParams, path: Option<&Path>) -> String {
    let Some(path) = path else {
        return p.mode.r5_name().to_string();
    };
    let layer = layer.expect("transit");
    let mut parts = vec![p.mode.r5_name().to_string()];
    for l in &path.legs {
        if let PathLeg::Ride { pattern, .. } = *l {
            let pat = &layer.patterns[pattern as usize];
            let mode = match route_type_mode(pat.route_type) {
                Some(Some(m)) => m.name(),
                _ => "AIR",
            };
            let r = &layer.routes[layer.pattern_route[pattern as usize] as usize];
            let name = r
                .short_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&r.route_id);
            parts.push(format!("{mode} {name}"));
        }
    }
    parts.push(p.egress_mode.r5_name().to_string());
    parts.join(" > ")
}
