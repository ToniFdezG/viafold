//! Optional pedestrian links on explicitly tagged multipolygon perimeters.
//! Only use existing consecutive way nodes. Never draw a chord through
//! the polygon or connect rings by proximity.
use super::{AccessProfile, Extract, NodeData, WayData, ALLOWS_PEDESTRIAN, LINKABLE};
use crate::osm::pbf::{tag, MemberKind, Relation};
use crate::street::profile::obstruction;
use std::collections::{HashMap, HashSet};

/// A relation can confer walking access only when the member and all
/// its nodes also permit it. Leave ambiguous and conditional rules out.
pub(super) fn permitted(tags: &[(&str, &str)], profile: AccessProfile) -> bool {
    if profile != AccessProfile::Standard && obstruction(tags) {
        return false;
    }
    tags.iter().all(|&(key, value)| match key {
        "access" | "foot" => matches!(value, "yes" | "designated" | "permissive" | "official"),
        "barrier" | "tunnel" | "covered" | "bridge" | "indoor" | "oneway" | "construction"
        | "proposed" | "disused" | "abandoned" | "demolished" | "razed" => value == "no",
        "highway" => !matches!(
            value,
            "construction" | "proposed" | "disused" | "abandoned" | "demolished" | "razed"
        ),
        // The street builder omits every building from junction counts.
        "level" | "layer" | "building" => false,
        "entrance" => value != "emergency",
        _ => {
            !key.starts_with("foot:")
                && !key.starts_with("access:")
                && !key.starts_with("oneway:foot")
        }
    })
}

pub(super) fn selected(tags: &[(&str, &str)], profile: AccessProfile) -> bool {
    tag(tags, "type") == Some("multipolygon")
        && tag(tags, "highway") == Some("pedestrian")
        && matches!(tag(tags, "area"), None | Some("yes"))
        && permitted(tags, profile)
}

pub(super) fn way(
    id: i64,
    tags: &[(&str, &str)],
    members: &[i64],
    profile: AccessProfile,
) -> Option<WayData> {
    let ordinary = WayData::compile(tags, profile);
    if members.is_empty()
        || id < members[0]
        || id > members[members.len() - 1]
        || members.binary_search(&id).is_err()
    {
        return ordinary;
    }
    let mut data = ordinary.unwrap_or_default();
    // A routable member keeps all its own rules. A non-routable
    // highway or a parking area must never acquire implicit access.
    data.boundary_allowed = permitted(tags, profile)
        && !data.parking
        && if data.routable {
            data.forward & data.backward & ALLOWS_PEDESTRIAN != 0 && !data.blocked
        } else {
            tag(tags, "highway").is_none()
                && tag(tags, "railway").is_none()
                && tag(tags, "waterway").is_none()
        };
    Some(data)
}

/// Validate topological rings independently of way order or direction.
/// Each node needs exactly two distinct neighbours on one kind of ring.
/// Shared junctions between different rings are ambiguous and skipped.
#[derive(Clone, Copy)]
struct Vertex {
    outer: bool,
    first: i64,
    complete: bool,
}

fn visit(vertices: &mut HashMap<i64, Vertex>, id: i64, next: i64, outer: bool) -> bool {
    use std::collections::hash_map::Entry;
    match vertices.entry(id) {
        Entry::Vacant(slot) => {
            slot.insert(Vertex {
                outer,
                first: next,
                complete: false,
            });
            true
        }
        Entry::Occupied(mut slot) => {
            let v = slot.get_mut();
            if v.outer != outer || v.complete || v.first == next {
                return false;
            }
            v.complete = true;
            true
        }
    }
}

fn perimeter(ex: &Extract, nodes: &[NodeData], relation: &Relation) -> Option<Vec<usize>> {
    let mut vertices = HashMap::new();
    let mut ways = Vec::new();
    for m in &relation.members {
        if m.kind != MemberKind::Way {
            return None;
        }
        let outer = match m.role.as_str() {
            "outer" => true,
            "inner" => false,
            _ => return None,
        };
        let idx = ex.ways.binary_search_by_key(&m.id, |w| w.id).ok()?;
        let way = &ex.ways[idx];
        if outer {
            if !way.data.boundary_allowed {
                return None;
            }
            if !way.data.routable {
                ways.push(idx);
            }
        }
        let mut previous = None;
        for &id in &way.nodes {
            let at = ex.node_index(id)?;
            let coord = (ex.lat[at], ex.lon[at]);
            if coord.0 == i32::MIN || coord.1 == i32::MIN || (outer && nodes[at].blocks_boundary())
            {
                return None;
            }
            if let Some((from, point)) = previous {
                if point == coord
                    || !visit(&mut vertices, from, id, outer)
                    || !visit(&mut vertices, id, from, outer)
                {
                    return None;
                }
            }
            previous = Some((id, coord));
        }
    }
    vertices.values().all(|v| v.complete).then_some(ways)
}

/// Validate against the original members before granting any new
/// permissions. Only restrictions need to survive edge construction.
pub(super) fn apply(ex: &mut Extract, nodes: &[NodeData], profile: AccessProfile) {
    let mut promote = HashSet::new();
    for relation in &ex.relations {
        if relation.tags.get("type") != Some("multipolygon") {
            continue;
        }
        if let Some(ways) = perimeter(ex, nodes, relation) {
            promote.extend(ways);
        }
    }
    // Use the ordinary footway class and speeds. The parent relation
    // contributes permission to walk in either direction and nothing else.
    let mut path =
        WayData::compile(&[("highway", "footway")], profile).expect("footways are routable");
    path.forward = ALLOWS_PEDESTRIAN | LINKABLE;
    path.backward = path.forward;
    for index in promote {
        ex.ways[index].data = path;
    }
    ex.relations
        .retain(|r| r.tags.get("type") == Some("restriction"));
    ex.ways.retain(|w| w.data.parking || w.data.routable);
}
