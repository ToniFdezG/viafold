// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The `osm_link_ids = TRUE` columns: the OpenStreetMap ways and the
//! street edges of each street leg (the stops of each ride, reported with
//! them, are always known: see `RideRef`).
//!
//! A street leg's ids come from R5's `StreetSegment.streetEdges` (direct
//! trips, access legs and walks between stops) or from
//! `EgressPath.build` (the leg from the last stop): one entry per edge
//! traversed, the egress leg's partial edge included when it has a length.
//! `StreetSegment` merges entries first (`compactEdges`): an entry joins the
//! previous group when both are "similar", and the group keeps its first
//! edge. Similar means the same mode, and either both "continue" on a street
//! of the same name, or both turn on a roundabout. The network has no
//! street names (R5 drops its OSM database once the network is built, and
//! `StreetLayer.getNameEdgeIdx` then returns null for every edge), so only
//! the roundabout rule applies: an edge of a `junction=roundabout` way,
//! after the first edge of the leg, joins a group that starts on such an
//! edge with the same mode. Kept then are, in order and once each, the
//! OSM way id of each group's edge and that edge's index, when the way id
//! is positive (connectors have none).

use crate::street::flags::ROUNDABOUT;
use crate::street::p2p::Router;
use crate::street::{Mode, StreetNetwork};

/// The ids of one street leg (empty lists for most legs).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Links {
    pub(crate) osm: Vec<i64>,
    pub(crate) edges: Vec<u32>,
    pub(super) station: Option<Box<StationTrace>>,
}

/// Ordered directed station edge IDs and the charged seconds in a
/// detailed path. Allocate only for legs that use a station edge.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct StationTrace {
    pub(super) steps: Vec<(u32, u32)>,
    pub(super) rate: crate::transit::station::Rate,
    pub(super) mixed: bool,
    pub(super) endpoint: bool,
}

impl Links {
    pub(super) fn with_station(mut self, r: &Router, mut last: u32, reverse: bool) -> Self {
        if !r.net.has_station_edges {
            return self;
        }
        let mut steps = Vec::new();
        let mut mixed = false;
        while last != crate::street::p2p::NONE {
            let at = &r.states[last as usize];
            if at.back_edge >= 0 && at.back != crate::street::p2p::NONE {
                let edge = at.back_edge as usize;
                let id = r.net.pair_way.get(edge / 2);
                if r.net.edge_flags[edge] & crate::street::flags::PATHWAY != 0 {
                    let seconds =
                        at.dur.saturating_sub(r.states[at.back as usize].dur).max(0) as u32;
                    if let Ok(index) = u32::try_from(-1i64 - id) {
                        if let Some(key) = index.checked_mul(2) {
                            steps.push((key + (edge & 1) as u32, seconds));
                        }
                    }
                } else if id > 0 {
                    mixed = true;
                }
            }
            last = at.back;
        }
        if !steps.is_empty() {
            if !reverse {
                steps.reverse();
            }
            self.station = Some(Box::new(StationTrace {
                steps,
                mixed,
                endpoint: r.is_station_walk(),
                rate: r.req.rate,
            }));
        }
        self
    }
}

/// The edges of the path ending at state `last`, with the mode each was
/// traversed by (`StreetPath.getStates()`, states with a back edge).
pub(crate) fn path_edges(r: &Router, last: u32) -> Vec<(u32, Mode)> {
    r.path(last)
        .into_iter()
        .filter_map(|id| {
            let s = &r.states[id as usize];
            (s.back_edge >= 0).then_some((s.back_edge as u32, s.mode))
        })
        .collect()
}

/// `StreetSegment` (`compactEdges`) then `TripLeg`'s lists.
pub(crate) fn compacted(net: &StreetNetwork, edges: &[(u32, Mode)]) -> Links {
    let mut heads = Vec::with_capacity(edges.len());
    // the group's first edge, its mode and whether it turns on a roundabout
    let mut head: Option<(u32, Mode, bool)> = None;
    for (i, &(e, mode)) in edges.iter().enumerate() {
        let circle = i > 0 && net.edge_flags[e as usize] & ROUNDABOUT != 0;
        if let Some((h, hm, hc)) = head {
            if hc && circle && hm == mode {
                continue;
            }
            heads.push(h);
        }
        head = Some((e, mode, circle));
    }
    if let Some((h, _, _)) = head {
        heads.push(h);
    }
    lists(net, heads)
}

/// `TripLeg`'s lists from every edge given, in order.
pub(crate) fn lists(net: &StreetNetwork, edges: impl IntoIterator<Item = u32>) -> Links {
    let mut l = Links::default();
    for e in edges {
        let osm = net.pair_way.get(e as usize / 2);
        if osm > 0 {
            // LinkedHashSet.add: the first time only
            if !l.osm.contains(&osm) {
                l.osm.push(osm);
            }
            if !l.edges.contains(&e) {
                l.edges.push(e);
            }
        }
    }
    l
}

/// `LinkedHashSet.toString()`: `[a, b, c]`, `[]` when empty.
pub(crate) fn list_text<T: std::fmt::Display>(v: &[T]) -> String {
    let mut s = String::from("[");
    for (i, x) in v.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        s.push_str(&x.to_string());
    }
    s.push(']');
    s
}
