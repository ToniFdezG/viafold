// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Turn restrictions from OSM `type=restriction` relations (R5
//! `StreetLayer.applyTurnRestriction`). Restrictions apply to cars only.

use super::build::Extract;
use super::StreetNetwork;
use crate::osm::pbf::{tag, MemberKind};

/// A turn restriction over directed edges: from `from_edge`, through
/// `via_edges` in order, onto `to_edge`. A `no_` restriction forbids reaching
/// `to_edge` that way; an `only_` one forbids everything else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRestriction {
    /// OSM relation id.
    pub relation: i64,
    pub only: bool,
    pub from_edge: u32,
    pub via_edges: Vec<u32>,
    pub to_edge: u32,
}

/// Most partial paths the via-way search keeps. R5 enumerates every
/// ordering of the via ways that chains from the from-way, which grows
/// factorially when via ways share nodes; a relation that needs more paths
/// than this is dropped, as R5 drops one it cannot resolve. Real
/// restrictions (one to a few via ways in a chain) need a handful.
const MAX_VIA_PATHS: usize = 1_000;

/// Build the network's restrictions. `vertex_of` maps an OSM node id to the
/// last vertex created for it (R5 `vertexIndexForOsmNode`).
pub(crate) fn apply_turn_restrictions(
    net: &mut StreetNetwork,
    ex: &Extract,
    vertex_of: &dyn Fn(i64) -> Option<u32>,
) {
    let mut relations: Vec<_> = ex.relations.iter().collect();
    relations.sort_by_key(|r| r.id);
    for rel in relations {
        if let Some(r) = restriction_from_relation(net, ex, vertex_of, rel) {
            // StreetLayer.addReverseTurnRestriction
            if r.only {
                let remapped = remap(net, &r);
                net.reverse_restrictions.extend(remapped);
            } else {
                net.reverse_restrictions.push(r.clone());
            }
            net.restrictions.push(r);
        }
    }
    net.restriction_starts = net
        .restrictions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.from_edge, i as u32))
        .collect();
    net.restriction_starts.sort_unstable();
    for &(e, _) in &net.restriction_starts {
        net.edge_flags[e as usize] |= super::flags::RESTRICTION_START;
    }
}

/// `TurnRestriction.remap`: an `only_` restriction as the `no_` ones that
/// R5's reverse searches use instead. From the end of the from edge and of
/// each via edge, every edge out of it that cars or bicycles may use and
/// that is not the next one of the restriction gets a `no_` restriction
/// from the from edge, through the via edges so far, onto that edge. The
/// edges out of a vertex are the lists as they are when restrictions are
/// built (R5's `outgoingEdges` before they are rebuilt).
fn remap(net: &StreetNetwork, r: &TurnRestriction) -> Vec<TurnRestriction> {
    use super::flags::{ALLOWS_BIKE, ALLOWS_CAR};
    let mut out = Vec::new();
    let n = r.via_edges.len();
    for pos in 0..=n {
        // pos 0 is R5's -1: the from edge
        let current = if pos == 0 {
            r.from_edge
        } else {
            r.via_edges[pos - 1]
        };
        let next = if pos < n { r.via_edges[pos] } else { r.to_edge };
        let v = net.edge_to(current as usize);
        for &e in net.out_edges(v) {
            if e == next {
                continue;
            }
            if net.edge_flags[e as usize] & (ALLOWS_CAR | ALLOWS_BIKE) != 0 {
                out.push(TurnRestriction {
                    relation: r.relation,
                    only: false,
                    from_edge: r.from_edge,
                    via_edges: r.via_edges[..pos].to_vec(),
                    to_edge: e,
                });
            }
        }
    }
    out
}

/// The unique edge among `edges` whose OSM way is `way`; `Err` if there are
/// two (R5 treats that as ambiguous), `Ok(None)` if there is none.
fn unique_edge_of_way(
    net: &StreetNetwork,
    edges: impl Iterator<Item = u32>,
    way: i64,
) -> Result<Option<u32>, ()> {
    let mut found = None;
    for e in edges {
        if net.pair_way[e as usize / 2] == way {
            if found.is_some() {
                return Err(());
            }
            found = Some(e);
        }
    }
    Ok(found)
}

fn restriction_from_relation(
    net: &StreetNetwork,
    ex: &Extract,
    vertex_of: &dyn Fn(i64) -> Option<u32>,
    rel: &crate::osm::pbf::Relation,
) -> Option<TurnRestriction> {
    let kind = rel.tags.get("restriction")?;
    let only = if kind.starts_with("no_") {
        false
    } else if kind.starts_with("only_") {
        true
    } else {
        return None;
    };
    let mut from = None;
    let mut to = None;
    let mut via = Vec::new();
    for m in &rel.members {
        match m.role.as_str() {
            "from" => {
                if from.is_some() || m.kind != MemberKind::Way {
                    return None;
                }
                from = Some(m);
            }
            "to" => {
                if to.is_some() || m.kind != MemberKind::Way {
                    return None;
                }
                to = Some(m);
            }
            "via" => via.push(m),
            _ => {}
        }
        // every way and node member must exist in the file
        let present = match m.kind {
            MemberKind::Way => ex.member_ways_present.binary_search(&m.id).is_ok(),
            MemberKind::Node => ex.member_nodes_present.binary_search(&m.id).is_ok(),
            MemberKind::Relation => true,
        };
        if !present {
            return None;
        }
    }
    let (from, to) = (from?, to?);
    if via.is_empty() {
        return None;
    }
    let via_ways = via.iter().any(|m| m.kind == MemberKind::Way);
    let via_nodes = via.iter().any(|m| m.kind == MemberKind::Node);
    if via.iter().any(|m| m.kind == MemberKind::Relation)
        || (via_ways && via_nodes)
        || (via_nodes && via.len() > 1)
    {
        return None;
    }

    if via_nodes {
        let v = vertex_of(via[0].id)? as usize;
        let from_edge = unique_edge_of_way(net, net.in_edges(v), from.id).ok()?;
        let to_edge = unique_edge_of_way(net, net.out_edges(v).iter().copied(), to.id).ok()?;
        return Some(TurnRestriction {
            relation: rel.id,
            only,
            from_edge: from_edge?,
            via_edges: Vec::new(),
            to_edge: to_edge?,
        });
    }

    // Via ways: find the unique node path from the from-way through the via
    // ways to the to-way. Ways that are not routable have no edges, so the
    // restriction is dropped as R5 eventually does. The search gives up past
    // MAX_VIA_PATHS partial paths.
    // Only via-way relations need this lookup. The extract retains
    // member ways in ascending ID order, with duplicate IDs resolved.
    let lookup = |id: &i64| {
        let i = ex.ways.binary_search_by_key(id, |w| w.id).ok()?;
        ex.ways.get(i)
    };
    let from_way = lookup(&from.id)?;
    let to_way = lookup(&to.id)?;
    let via_ids: Vec<i64> = via.iter().map(|m| m.id).collect();
    let via_way_nodes: Vec<&[i64]> = via_ids
        .iter()
        .map(|id| lookup(id).map(|w| w.nodes.as_slice()))
        .collect::<Option<_>>()?;

    let mut nodes: Vec<Vec<i64>> = Vec::new();
    let mut paths: Vec<Vec<i64>> = Vec::new();
    for &node in &from_way.nodes {
        for (pos, vn) in via_way_nodes.iter().enumerate() {
            for &via_node in *vn {
                if node == via_node {
                    if nodes.len() == MAX_VIA_PATHS {
                        return None;
                    }
                    nodes.push(vec![node]);
                    paths.push(vec![via_ids[pos]]);
                }
            }
        }
    }
    for round in 0..via.len() - 1 {
        let (prev_nodes, prev_paths) = (std::mem::take(&mut nodes), std::mem::take(&mut paths));
        for (pn, pw) in prev_nodes.iter().zip(&prev_paths) {
            let way = lookup(&pw[round])?;
            for &node in &way.nodes {
                for (pos, &via_id) in via_ids.iter().enumerate() {
                    if pw.contains(&via_id) {
                        continue;
                    }
                    for &via_node in via_way_nodes[pos] {
                        if via_node == node {
                            if nodes.len() == MAX_VIA_PATHS {
                                return None;
                            }
                            let mut nn = pn.clone();
                            nn.push(node);
                            let mut nw = pw.clone();
                            nw.push(via_id);
                            nodes.push(nn);
                            paths.push(nw);
                        }
                    }
                }
            }
        }
    }
    let mut path_nodes: Option<Vec<i64>> = None;
    let mut path_ways: &[i64] = &[];
    for (pn, pw) in nodes.iter().zip(&paths) {
        let final_way = lookup(pw.last()?)?;
        for &node in &final_way.nodes {
            for &to_node in &to_way.nodes {
                if node == to_node {
                    if path_nodes.is_some() {
                        return None; // ambiguous
                    }
                    let mut p = pn.clone();
                    p.push(node);
                    path_nodes = Some(p);
                    path_ways = pw;
                }
            }
        }
    }
    let path_nodes = path_nodes?;

    let from_vertex = vertex_of(path_nodes[0])? as usize;
    let from_edge = unique_edge_of_way(net, net.in_edges(from_vertex), from.id).ok()?;
    let to_vertex = vertex_of(*path_nodes.last()?)? as usize;
    let to_edge = unique_edge_of_way(net, net.out_edges(to_vertex).iter().copied(), to.id).ok()?;
    let (from_edge, to_edge) = (from_edge?, to_edge?);
    let mut via_edges = Vec::new();
    for nidx in (1..path_nodes.len()).rev() {
        let way_id = path_ways[nidx - 1];
        let v = vertex_of(path_nodes[nidx])? as usize;
        via_edges.push(unique_edge_of_way(net, net.in_edges(v), way_id).ok()??);
    }
    via_edges.reverse();
    Some(TurnRestriction {
        relation: rel.id,
        only,
        from_edge,
        via_edges,
        to_edge,
    })
}

/// Relations worth reading for the street network.
pub(crate) fn is_restriction(t: &[(&str, &str)]) -> bool {
    tag(t, "type") == Some("restriction")
}
