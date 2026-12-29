// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Shared stop lookup, transfer paths and egress geometry.

use super::geom::{edge_line, line_length_m, Line};
use super::links::{self, Links};
use super::{street_path_line, Leg};
use crate::street::link::{find_split, Split};
use crate::street::p2p::{Router, NONE};
use crate::street::stops::StopIndex;
use crate::street::{Mode, StreetNetwork};
use crate::transit::matrix::weekday;
use crate::transit::matrix::TransitData;
use crate::{RouteError, TransitLayer, TripOptionsParams};

/// What every pair of a call shares.
pub(crate) struct Planner<'a> {
    pub(super) net: &'a StreetNetwork,
    pub(super) layer: &'a TransitLayer,
    pub(super) data: &'a TransitData,
    pub(super) p: &'a TripOptionsParams,
    /// Reverse lookup over the linked stop vertices.
    pub(super) vertex_stop: StopIndex,
    /// Patterns and services in the request, in layer order.
    pub(super) allowed: Vec<bool>,
    pub(super) active: Vec<bool>,
}

/// R5's `TransitLayer.TRANSFER_DISTANCE_LIMIT_METERS`.
const TRANSFER_DISTANCE_LIMIT_M: i32 = 1000;

pub(super) fn stop_index(layer: &TransitLayer) -> StopIndex {
    StopIndex::new(&layer.stop_vertex, |s| {
        !layer.mapped_station(s) || !layer.patterns_for_stop[s].is_empty()
    })
}

impl<'a> Planner<'a> {
    pub(super) fn new(
        net: &'a StreetNetwork,
        layer: &'a TransitLayer,
        data: &'a TransitData,
        p: &'a TripOptionsParams,
    ) -> Result<Self, RouteError> {
        let active = layer.active_services(p.date, weekday(p.date));
        let allowed = layer
            .allowed_patterns(&active, &p.transit_modes, p.routes.as_ref())
            .map_err(RouteError::Invalid)?;
        let vertex_stop = stop_index(layer);
        Ok(Planner {
            net,
            layer,
            data,
            p,
            vertex_stop,
            allowed,
            active,
        })
    }

    /// `Trip.newStopTransferLeg`: a walk between two stops as a straight
    /// line between their vertices (empty when either is unlinked or they
    /// are the same stop), `(int)` its planar length as its distance.
    pub(super) fn stop_transfer_leg(&self, from: u32, to: u32, duration: i32) -> Leg {
        let (net, layer) = (self.net, self.layer);
        let (a, b) = (
            layer.stop_vertex[from as usize],
            layer.stop_vertex[to as usize],
        );
        let line: Line = if from != to && a >= 0 && b >= 0 {
            let pt = |v: i32| {
                let v = v as usize;
                [f64::from(net.v_lon[v]) / 1e7, f64::from(net.v_lat[v]) / 1e7]
            };
            vec![pt(a), pt(b)]
        } else {
            Vec::new()
        };
        let planar = match line.as_slice() {
            [p, q] => ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt(),
            _ => 0.0,
        };
        Leg {
            mode: Mode::Walk.r5_name().to_string(),
            duration,
            wait: 0,
            route: String::new(),
            line,
            distance: planar as i32,
            links: Links::default(),
            ride: None,
            expected_wait: false,
        }
    }

    /// `TripLeg.augmentTransitLeg` for a walk between stops: routed again
    /// on foot, at most 1 km, toward the second stop's coordinates; the
    /// path replaces the line and gives the distance, the duration stays
    /// RAPTOR's.
    pub(super) fn route_transfer(&self, leg: &mut Leg, from: u32, to: u32, scratch: &mut Vec<u32>) {
        if self.p.timing.walk_intersections
            || self.p.timing.stairs_time_factor != 1.0
            || self.data.transfers.fractional_from(from)
            || self.layer.mapped_station(from as usize)
            || self.layer.mapped_station(to as usize)
        {
            if let Some((r, last)) = self.transfer_path(from, to) {
                leg.line = street_path_line(&r, last);
                leg.distance = line_length_m(&leg.line);
                if self.p.osm_link_ids {
                    leg.links = links::compacted(self.net, &links::path_edges(&r, last));
                }
                leg.links = std::mem::take(&mut leg.links).with_station(&r, last, false);
            } else {
                leg.line.clear();
                leg.distance = 0;
            }
            return;
        }
        let (net, layer, p) = (self.net, self.layer, self.p);
        let (a, b) = (
            layer.stop_vertex[from as usize],
            layer.stop_vertex[to as usize],
        );
        if a < 0 || b < 0 {
            return;
        }
        let mut r = Router::new(net, Mode::Walk, p.req(), false);
        r.distance_limit_m = TRANSFER_DISTANCE_LIMIT_M;
        r.set_origin_vertex(a as u32);
        let (lat, lon) = (
            f64::from(net.v_lat[b as usize]) / 1e7,
            f64::from(net.v_lon[b as usize]) / 1e7,
        );
        let dest = find_split(net, lat, lon, Mode::Walk, scratch);
        if let Some(ds) = dest {
            r.set_destination(ds);
        }
        r.route(&p.cancel);
        let Some(ds) = dest else { return };
        let Some(last) = r.final_state(&ds) else {
            return;
        };
        leg.line = street_path_line(&r, last);
        leg.distance = line_length_m(&leg.line);
        if p.osm_link_ids {
            leg.links = links::compacted(net, &links::path_edges(&r, last));
        }
    }
    /// Use the linked stop vertices in both timing and geometry.
    pub(super) fn transfer_path(&self, from: u32, to: u32) -> Option<(Router<'_>, u32)> {
        let a = u32::try_from(self.layer.stop_vertex[from as usize]).ok()?;
        let b = u32::try_from(self.layer.stop_vertex[to as usize]).ok()?;
        let mut r = Router::new(self.net, Mode::Walk, self.p.req(), false);
        r.distance_limit_m = TRANSFER_DISTANCE_LIMIT_M;
        r.set_origin_vertex(a);
        r.target_vertex = Some(b);
        r.route(&self.p.cancel);
        let last = r.state_at_vertex(b)?;
        Some((r, last))
    }
}

/// Check the destination seed without decoding any geometry. A selected
/// journey can draw the line using exactly the same state chain later.
pub(super) fn valid_egress(r: &Router, st: u32, split: &Split) -> bool {
    trace_egress(r, st, split, |_| {}).is_some()
}

enum WalkEnd {
    Entrance,
    Street { from_zero: bool },
}

/// Visit full edges from stop to destination. Only street seeds need a
/// final partial edge from one end of the destination split.
fn trace_egress(
    r: &Router,
    mut state: u32,
    split: &Split,
    mut visit: impl FnMut(u32),
) -> Option<WalkEnd> {
    let seed = loop {
        let s = &r.states[state as usize];
        if s.back == NONE {
            break s;
        }
        visit(s.back_edge as u32);
        state = s.back;
    };
    if seed.back_edge == -1 && r.is_station_walk() {
        Some(WalkEnd::Entrance)
    } else if seed.back_edge == split.edge as i32 && seed.vertex == split.vertex0 {
        Some(WalkEnd::Street { from_zero: true })
    } else if seed.back_edge == split.edge as i32 + 1 && seed.vertex == split.vertex1 {
        Some(WalkEnd::Street { from_zero: false })
    } else {
        None
    }
}

/// `EgressPath.build`: the edges from the stop's state back to the
/// seed at the destination's split, the part of the split edge up to the
/// split point, and the destination itself; consecutive equal points
/// once. With the line, the edges of its `streetEdges` (the partial edge
/// when it has a length). `None` when the path does not end at a seed
/// (R5's `InvalidOriginException`).
pub(super) fn egress_line(
    r: &Router,
    st: u32,
    split: &Split,
    d: (f64, f64),
) -> Option<(Line, Vec<u32>)> {
    let mut line: Line = Vec::new();
    let mut edges = Vec::new();
    let append = |line: &mut Line, pts: &[[f64; 2]]| {
        for &p in pts {
            if line.last() != Some(&p) {
                line.push(p);
            }
        }
    };
    let end = trace_egress(r, st, split, |edge| {
        append(&mut line, &edge_line(r.net, edge as usize));
        edges.push(edge);
    })?;
    let WalkEnd::Street { from_zero: from0 } = end else {
        return Some((line, edges));
    };
    let full = edge_line(r.net, split.edge as usize);
    let seg = split.seg as usize;
    let mut partial: Line = if from0 {
        full[..=seg].to_vec()
    } else {
        full[seg + 1..].iter().rev().copied().collect()
    };
    partial.push([
        f64::from(split.fixed_lon) / 1e7,
        f64::from(split.fixed_lat) / 1e7,
    ]);
    if partial.len() == 1 {
        partial.push(partial[0]);
    }
    append(&mut line, &partial);
    let split = r.cost_split(*split);
    let partial_mm = if from0 {
        split.distance0_mm
    } else {
        split.distance1_mm
    };
    if partial_mm > 0 {
        edges.push(if from0 { split.edge } else { split.edge + 1 });
    }
    append(&mut line, &[[d.1, d.0]]);
    if line.len() == 1 {
        line.push(line[0]);
    }
    Some((line, edges))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egress_screen_and_geometry_agree_on_valid_and_unrelated_seeds() {
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let net = graph.street();
        let d = (38.905, -77.0405);
        let split = find_split(net, d.0, d.1, Mode::Walk, &mut Vec::new()).unwrap();
        let other = find_split(net, 38.909, -77.03, Mode::Walk, &mut Vec::new()).unwrap();
        assert_ne!(split.edge, other.edge);
        let mut r = Router::new(net, Mode::Walk, TripOptionsParams::default().req(), true);
        r.time_limit = 300;
        assert!(r.set_egress_origin(split));
        r.route(&crate::CancelToken::new());
        assert!(r.states.len() > 2);
        for id in 0..r.states.len() as u32 {
            for (end, expected) in [(split, true), (other, false)] {
                assert_eq!(valid_egress(&r, id, &end), expected);
                assert_eq!(egress_line(&r, id, &end, d).is_some(), expected);
            }
        }
    }
}
