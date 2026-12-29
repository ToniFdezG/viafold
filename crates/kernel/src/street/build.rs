// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Building a [`StreetNetwork`] from an OpenStreetMap PBF extract, following
//! R5 7.6 `StreetLayer.loadFromOsm`.

mod areas;
mod attributes;

use super::flags::*;
use super::geom::{
    first_last_angles, haversine_m, node_fixed, radians_to_brads, vertex_fixed, FIXED_FACTOR,
};
use super::labels::lts_of;
use super::vertex_flags::*;
use super::{link, AccessProfile, StreetNetwork};
use crate::osm::pbf::{self, read_pbf, PbfError, ReadOptions};
use crate::NetworkError;
use attributes::{park_ride, NodeData, WayData};
use std::borrow::Cow;

pub(super) type Extract = pbf::Extract<WayData, NodeData>;
pub(super) type Way = pbf::Way<WayData>;

/// Smallest street component kept per mode (R5 `MIN_SUBGRAPH_SIZE`).
pub const MIN_SUBGRAPH_SIZE: usize = 40;

/// Options for [`build_network`](crate::build_network) and [`build_from_dir`](crate::build_from_dir).
/// Fill it in by changing the fields of [`BuildOptions::default()`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct BuildOptions {
    /// Pedestrian and scheduled transit access rules, shared by every search.
    pub profile: AccessProfile,
    /// Connect eligible outer member ways of pedestrian multipolygons
    /// on foot. Off by default. This adds a relation scan during import.
    /// No links cross the interior or join different rings.
    pub pedestrian_boundaries: bool,
    /// Worker threads for reading the PBF; 0 (the default) means all cores,
    /// and more than the cores available are not used.
    pub n_threads: usize,
    /// Build the transit layer even from GTFS feeds with errors of
    /// priority `HIGH`. By default (`false`) each feed is first checked as
    /// [`gtfs_errors`](crate::gtfs_errors) checks it, and
    /// the build fails when any feed has an error
    /// of priority `HIGH`, or is one gtfs-lib fails to load at all (see
    /// [`NetworkError::high_priority_gtfs_errors`](crate::NetworkError::high_priority_gtfs_errors)).
    /// With `true` Viafold skips this check and builds what it can
    /// read, leaving out trips that refer to stops or routes that do not
    /// exist, and [`TransitLayer::feed_warnings`](crate::TransitLayer::feed_warnings)
    /// says which feeds would have been refused, and why.
    pub ignore_gtfs_errors: bool,
    /// The slope cost function for walking and cycling, applied from an
    /// elevation raster: [`build_from_dir`](crate::build_from_dir) reads the
    /// directory's `.tif` file, and
    /// [`build_from_bytes_with_elevation`](crate::build_from_bytes_with_elevation)
    /// takes its bytes. [`Elevation::None`](crate::Elevation::None) (the
    /// default) ignores any raster; so does a build with no raster, and so
    /// does [`build_network`](crate::build_network), which reads a `.pbf` file only.
    pub elevation: crate::Elevation,
}

/// The work of [`crate::build_network`].
pub(crate) fn build_network(
    path: impl AsRef<std::path::Path>,
    opts: &BuildOptions,
) -> Result<StreetNetwork, NetworkError> {
    let path = path.as_ref();
    let bytes = std::fs::read(path).map_err(|e| {
        NetworkError::osm(PbfError::InFile {
            path: path.to_path_buf(),
            error: Box::new(PbfError::Io(e)),
        })
    })?;
    build_network_from_bytes(path, Cow::Owned(bytes), opts).map(|x| x.0)
}

/// [`build_network`] from the bytes of a `.pbf` file; errors name the
/// file `name`.
pub(crate) fn build_network_from_bytes(
    name: &std::path::Path,
    bytes: Cow<'_, [u8]>,
    opts: &BuildOptions,
) -> Result<(StreetNetwork, super::stations::Stations), NetworkError> {
    let in_file = |error| {
        NetworkError::osm(PbfError::InFile {
            path: name.to_path_buf(),
            error: Box::new(error),
        })
    };
    let not_building = |t: &[(&str, &str)]| !t.iter().any(|(k, _)| *k == "building");
    let select = |tags: &[(&str, &str)]| areas::selected(tags, opts.profile);
    let members = if opts.pedestrian_boundaries {
        pbf::way_members(&bytes, opts.n_threads, &select).map_err(in_file)?
    } else {
        Vec::new()
    };
    let boundaries = !members.is_empty();
    let read = ReadOptions {
        way: &|id, tags| areas::way(id, tags, &members, opts.profile),
        relation_filter: Some(&|tags| {
            super::restrictions::is_restriction(tags) || (boundaries && select(tags))
        }),
        node: &|tags| {
            if boundaries {
                NodeData::with_boundary(tags, opts.profile)
            } else {
                NodeData::compile(tags, opts.profile)
            }
        },
        ref_count_filter: Some(&not_building),
        poi_filter: Some(&|tags| park_ride(tags) || super::stations::metro(tags)),
        n_threads: opts.n_threads,
    };
    let mut ex = read_pbf(&bytes, &read).map_err(in_file)?;
    // A file-backed build can release its input before allocating edges.
    drop(bytes);
    drop(members);
    let mut stations = super::stations::Stations::default();
    // Only actual park-and-ride nodes can reach the parking linker.
    ex.pois.retain(|(id, lat, lon, tags)| {
        stations.add(*id, *lat, *lon, tags);
        tags.get("park_ride")
            .is_some_and(super::parkride::is_park_and_ride_value)
    });
    let net = network_from_extract(ex, opts.profile, boundaries);
    // Connectors (park-and-ride links) are the only pairs that do not come
    // from a way, and splits only exist where a street pair does.
    if net.edge_flags.iter().step_by(2).all(|&f| f & LINK != 0) {
        return Err(in_file(PbfError::NoStreets));
    }
    Ok((net, stations))
}

/// References to each extract node from the extract's ways without a
/// `building` tag, repeats within a way included (what the reader counts
/// with [`build_network`]'s `ref_count_filter`).
fn ref_counts_of_ways(ex: &Extract) -> Vec<u32> {
    let mut counts = vec![0u32; ex.node_ids.len()];
    for w in &ex.ways {
        if w.data.building {
            continue;
        }
        for &id in &w.nodes {
            if let Some(i) = ex.node_index(id) {
                counts[i] = counts[i].saturating_add(1);
            }
        }
    }
    counts
}

/// Builder state while ways are turned into edge pairs.
struct Builder<'a> {
    ex: &'a Extract,
    /// Vertex currently mapped to each extract node, or `u32::MAX`.
    vertex_of: Vec<u32>,
    nodes: Vec<NodeData>,
    check_barriers: bool,
    net: StreetNetwork,
}

/// Build the network from an already-read extract. For R5's network the
/// extract must come from [`build_network`]'s read options (routable ways,
/// reference counts over non-building ways, node tags).
///
/// An extract read without reference counts (`ref_count_filter: None`) gets
/// them from its own non-building ways; ways the read filtered out then do
/// not count, so a node shared only with such a way is not an intersection.
/// A node without a latitude or longitude (`lat` or `lon` shorter than
/// `node_ids`) is treated as absent from the file, like `i32::MIN`.
fn network_from_extract(
    mut ex: Extract,
    profile: AccessProfile,
    boundaries: bool,
) -> StreetNetwork {
    let n = ex.node_ids.len();
    if ex.lat.len() != n || ex.lon.len() != n {
        ex.lat.resize(n, i32::MIN);
        ex.lon.resize(n, i32::MIN);
        for i in 0..n {
            if ex.lat[i] == i32::MIN || ex.lon[i] == i32::MIN {
                (ex.lat[i], ex.lon[i]) = (i32::MIN, i32::MIN);
            }
        }
    }
    if ex.ref_counts.len() != n {
        ex.ref_counts = ref_counts_of_ways(&ex);
    }
    // The PBF reader kept just the last occurrence of each way ID.
    ex.ways.sort_unstable_by_key(|w| w.id);
    let mut nodes = vec![NodeData::default(); n];
    for (id, data) in std::mem::take(&mut ex.node_data) {
        if let Some(i) = ex.node_index(id) {
            nodes[i] = data;
        }
    }
    if boundaries {
        areas::apply(&mut ex, &nodes, profile);
    }
    for value in ex.lat.iter_mut().chain(&mut ex.lon) {
        if *value != i32::MIN {
            *value = node_fixed(*value);
        }
    }
    let mut b = Builder {
        ex: &ex,
        vertex_of: vec![u32::MAX; n],
        nodes,
        check_barriers: profile != AccessProfile::Standard,
        net: StreetNetwork::default(),
    };
    let mut segment = Segment::default();
    for w in &ex.ways {
        if w.data.routable {
            b.add_way(w, &mut segment);
        }
    }
    drop(segment);
    let vertex_of = b.vertex_of;
    let mut net = b.net;
    drop(b.nodes);
    ex.ref_counts = Vec::new();

    // Park-and-ride: areas (ways, in id order) then nodes (in id order).
    let areas: Vec<Vec<(i32, i32)>> = ex
        .ways
        .iter()
        .filter(|w| w.data.parking)
        .filter_map(|w| {
            // R5 cannot handle a park-and-ride way with a missing node; skip it
            w.nodes
                .iter()
                .map(|&id| {
                    ex.node_index(id)
                        .filter(|&i| ex.lat[i] != i32::MIN)
                        .map(|i| (ex.lat[i], ex.lon[i]))
                })
                .collect::<Option<Vec<_>>>()
        })
        .collect();
    let pr_nodes: Vec<(f64, f64)> = ex
        .pois
        .iter()
        .map(|&(_, lat, lon, _)| {
            (
                f64::from(node_fixed(lat)) / FIXED_FACTOR,
                f64::from(node_fixed(lon)) / FIXED_FACTOR,
            )
        })
        .collect();
    // From this point only relation members need their original node
    // sequences. Retain the sorted order for restriction lookups.
    ex.ways
        .retain(|way| ex.member_ways_present.binary_search(&way.id).is_ok());
    ex.ways.shrink_to_fit();
    ex.pois = Vec::new();
    ex.lat = Vec::new();
    ex.lon = Vec::new();

    build_adjacency(&mut net);
    apply_intersection_lts(&mut net);
    prune_islands(&mut net, ALLOWS_CAR, false);
    prune_walking_islands(&mut net);
    prune_islands(&mut net, ALLOWS_BIKE, true);
    net.index = link::EdgeIndex::build(&net);

    super::parkride::apply_park_and_ride(&mut net, &areas, &pr_nodes);

    // R5 builds turn restrictions with the edge lists from before the
    // park-and-ride splits (they are rebuilt only afterwards), so do the same.
    let vertex_for_node = |id: i64| {
        ex.node_index(id)
            .map(|i| vertex_of[i])
            .filter(|&v| v != u32::MAX)
    };
    super::restrictions::apply_turn_restrictions(&mut net, &ex, &vertex_for_node);
    build_adjacency(&mut net);
    net
}

/// Share temporary geometry across segments, never across graph builds.
#[derive(Default)]
struct Segment {
    nodes: Vec<usize>,
    points: Vec<(f64, f64)>,
}

impl Builder<'_> {
    fn node(&self, id: i64) -> Option<usize> {
        self.ex
            .node_index(id)
            .filter(|&i| self.ex.lat[i] != i32::MIN)
    }

    /// R5 `getVertexIndexForOsmNode`: one vertex per node, except that an
    /// impassable node gets a fresh vertex at every reference.
    fn vertex(&mut self, i: usize) -> u32 {
        let v = self.vertex_of[i];
        if v != u32::MAX && self.net.v_flags[v as usize] & IMPASSABLE == 0 {
            return v;
        }
        let v = self.net.v_lat.len() as u32;
        self.net.v_lat.push(vertex_fixed(self.ex.lat[i]));
        self.net.v_lon.push(vertex_fixed(self.ex.lon[i]));
        self.net.v_flags.push(self.nodes[i].flags);
        self.vertex_of[i] = v;
        v
    }

    fn add_way(&mut self, w: &Way, segment: &mut Segment) {
        let Some((&first, rest)) = w.nodes.split_first() else {
            return;
        };
        segment.nodes.clear();
        if let Some(i) = self.node(first) {
            segment.nodes.push(i);
        }
        for (pos, &id) in rest.iter().enumerate() {
            let Some(i) = self.node(id) else {
                break; // an undefined later node ends the way
            };
            let intersection = self.ex.ref_counts[i] >= 2;
            let last = pos + 1 == rest.len();
            if !segment.nodes.is_empty() {
                segment.nodes.push(i);
            }
            if intersection || last || self.nodes[i].flags & IMPASSABLE != 0 {
                if segment.nodes.is_empty() {
                    // A missing first node still creates the first valid
                    // split vertex. The next segment can start there.
                    self.vertex(i);
                } else {
                    self.make_edge_pair(w, &segment.nodes, &mut segment.points);
                }
                segment.nodes.clear();
                segment.nodes.push(i);
            }
        }
    }

    fn make_edge_pair(&mut self, w: &Way, idx: &[usize], pts: &mut Vec<(f64, f64)>) {
        // Extend the envelope before any permission or length checks.
        for &i in idx {
            let (lat, lon) = (self.ex.lat[i], self.ex.lon[i]);
            let env = self.net.envelope.get_or_insert((lat, lat, lon, lon));
            env.0 = env.0.min(lat);
            env.1 = env.1.max(lat);
            env.2 = env.2.min(lon);
            env.3 = env.3.max(lon);
        }
        // Vertices are created first, even if the segment is dropped below.
        let v0 = self.vertex(idx[0]);
        let v1 = self.vertex(idx[idx.len() - 1]);
        let deg = |fixed: i32| f64::from(fixed) / FIXED_FACTOR;
        let mut length_m = 0.0;
        for p in idx.windows(2) {
            length_m += haversine_m(
                deg(self.ex.lat[p[0]]),
                deg(self.ex.lon[p[0]]),
                deg(self.ex.lat[p[1]]),
                deg(self.ex.lon[p[1]]),
            );
        }
        if length_m * 1000.0 > f64::from(i32::MAX) {
            return;
        }
        let length_mm = (length_m * 1000.0) as i32;

        let mut fwd = w.data.forward;
        let mut bwd = w.data.backward;
        if self.check_barriers && (w.data.blocked || idx.iter().any(|&i| self.nodes[i].blocked())) {
            let keep = !(ALLOWS_PEDESTRIAN | NO_THRU_TRAFFIC_PEDESTRIAN);
            fwd &= keep;
            bwd &= keep;
        }
        if (fwd | bwd) & ALL_PERMISSIONS == 0 {
            return;
        }
        let net = &mut self.net;
        net.pair_from.push(v0);
        net.pair_to.push(v1);
        net.pair_length_mm.push(length_mm);
        net.pair_way.push(w.id);
        net.pair_class.push(w.data.class);
        let start = net.geom.len() as u32;
        for &i in &idx[1..idx.len() - 1] {
            net.geom.edit().push((self.ex.lat[i], self.ex.lon[i]));
        }
        net.pair_geom.edit().push((start, net.geom.len() as u32));

        // Angles use the vertex coordinates at the ends and the node
        // coordinates in between (R5 getGeometry), as (lon, lat) degrees.
        pts.clear();
        pts.push((deg(net.v_lon[v0 as usize]), deg(net.v_lat[v0 as usize])));
        for &i in &idx[1..idx.len() - 1] {
            pts.push((deg(self.ex.lon[i]), deg(self.ex.lat[i])));
        }
        pts.push((deg(net.v_lon[v1 as usize]), deg(net.v_lat[v1 as usize])));
        let (first, last) = first_last_angles(pts);
        net.pair_in_brad.push(radians_to_brads(first));
        net.pair_out_brad.push(radians_to_brads(last));

        net.edge_flags.push(fwd);
        net.edge_flags.push(bwd);
        net.edge_speed_cms.push(w.data.forward_cms);
        net.edge_speed_cms.push(w.data.backward_cms);
    }
}

pub(crate) fn build_adjacency(net: &mut StreetNetwork) {
    let nv = net.n_vertices();
    let ne = net.n_edges();
    debug_assert_eq!(net.pair_from.len(), net.pair_to.len());
    debug_assert_eq!(net.pair_from.len() * 2, ne);
    let mut offsets = std::mem::take(&mut net.out_offsets);
    offsets.clear();
    offsets.resize(nv + 1, 0);
    let pairs = net.pair_from.iter().zip(&net.pair_to);
    for (&from, &to) in pairs.clone() {
        offsets[from as usize] += 1;
        offsets[to as usize] += 1;
    }
    // Inclusive prefix sums put row ends directly in the slots that will
    // become row starts. The sentinel stays at the total edge count.
    let mut end = 0;
    for offset in &mut offsets {
        end += *offset;
        *offset = end;
    }
    let mut edges = std::mem::take(&mut net.out_edges);
    edges.resize(ne, 0);
    let mut prepend = |vertex: u32, edge: u32| {
        let cursor = &mut offsets[vertex as usize];
        *cursor -= 1;
        edges[*cursor as usize] = edge;
    };
    for (pair, (&from, &to)) in pairs.enumerate().rev() {
        let forward = pair as u32 * 2;
        // Visit the odd edge first so a self-loop also ends in ID order.
        prepend(to, forward + 1);
        prepend(from, forward);
    }
    net.out_offsets = offsets;
    net.out_edges = edges;
}

/// For an idempotent update the two directions of each incident pair
/// can be visited together. A self-loop can be visited twice.
fn incident<'a>(offsets: &[u32], edges: &'a [u32], v: usize) -> impl Iterator<Item = u32> + 'a {
    let range = offsets[v] as usize..offsets[v + 1] as usize;
    edges[range].iter().flat_map(|&e| [e, e ^ 1])
}

/// Spread the highest LTS at each unsignalled vertex to every edge touching
/// it (R5 `applyIntersectionCosts`).
fn apply_intersection_lts(net: &mut StreetNetwork) {
    let nv = net.n_vertices();
    let mut stress = vec![0i32; nv]; // 0 = signalled, skipped
    for (v, s) in stress.iter_mut().enumerate() {
        if net.v_flags[v] & TRAFFIC_SIGNAL != 0 {
            continue;
        }
        let mut max_lts = 1;
        for e in incident(&net.out_offsets, &net.out_edges, v) {
            let f = net.edge_flags[e as usize];
            if f & BIKE_LTS_2 != 0 {
                max_lts = max_lts.max(2);
            }
            if f & BIKE_LTS_3 != 0 {
                max_lts = max_lts.max(3);
            }
            if f & BIKE_LTS_4 != 0 {
                max_lts = max_lts.max(4);
            }
        }
        *s = max_lts;
    }
    for (v, &s) in stress.iter().enumerate() {
        if s == 0 {
            continue;
        }
        for e in incident(&net.out_offsets, &net.out_edges, v) {
            let f = &mut net.edge_flags[e as usize];
            if *f & BIKE_LTS_EXPLICIT != 0 {
                continue;
            }
            let own = lts_of(*f & (BIKE_LTS_2 | BIKE_LTS_3 | BIKE_LTS_4));
            let lts = s.max(own);
            *f &= !LTS_MASK;
            *f |= match lts {
                1 => BIKE_LTS_1,
                2 => BIKE_LTS_2,
                3 => BIKE_LTS_3,
                _ => BIKE_LTS_4,
            };
        }
    }
}

/// A station exit may join a large walking network without a return
/// path, and an entry can face the other way. Count vertices across
/// both orientations, but leave the travel permissions directed.
///
/// Retain only the first few vertices for possible removal. A bit per
/// vertex and the live breadth-first queue suffice for a large component.
fn prune_walking_islands(net: &mut StreetNetwork) {
    use crate::transit::bitset::BitSet;
    use std::collections::VecDeque;

    let mut seen = BitSet::new(net.n_vertices());
    let mut queue = VecDeque::new();
    let mut small = [0u32; MIN_SUBGRAPH_SIZE];
    for start in 0..net.n_vertices() {
        if seen.get(start) {
            continue;
        }
        seen.set(start);
        queue.push_back(start as u32);
        let mut size = 0;
        while let Some(v) = queue.pop_front() {
            if size < small.len() {
                small[size] = v;
                size += 1;
            }
            for &edge in net.out_edges(v as usize) {
                let e = edge as usize;
                if (net.edge_flags[e] | net.edge_flags[e ^ 1]) & ALLOWS_PEDESTRIAN == 0 {
                    continue;
                }
                let other = net.edge_to(e);
                if !seen.get(other) {
                    seen.set(other);
                    queue.push_back(other as u32);
                }
            }
        }
        if size < small.len() {
            for &v in &small[..size] {
                for edge in incident(&net.out_offsets, &net.out_edges, v as usize) {
                    net.edge_flags[edge as usize] &= !ALLOWS_PEDESTRIAN;
                }
            }
        }
    }
}

/// Remove `mode_flag` around every vertex in a strongly connected component
/// smaller than [`MIN_SUBGRAPH_SIZE`] (R5 `TarjanIslandPruner`). For bikes the
/// component graph also follows walkable edges (`walk_counts`).
fn prune_islands(net: &mut StreetNetwork, mode_flag: u32, walk_counts: bool) {
    let usable = |f: u32| f & mode_flag != 0 || (walk_counts && f & ALLOWS_PEDESTRIAN != 0);
    let comp = strongly_connected_components(net, &usable);
    let mut size = vec![0usize; comp.iter().copied().max().map_or(0, |m| m as usize + 1)];
    for &c in &comp {
        size[c as usize] += 1;
    }
    for v in 0..net.n_vertices() {
        if size[comp[v] as usize] < MIN_SUBGRAPH_SIZE {
            for e in incident(&net.out_offsets, &net.out_edges, v) {
                net.edge_flags[e as usize] &= !mode_flag;
            }
        }
    }
}

/// Iterative Tarjan: component id of every vertex over the edges `usable`
/// accepts.
fn strongly_connected_components(net: &StreetNetwork, usable: &dyn Fn(u32) -> bool) -> Vec<u32> {
    const UNVISITED: u32 = u32::MAX;
    let nv = net.n_vertices();
    let mut index = vec![UNVISITED; nv];
    let mut low = vec![0u32; nv];
    let mut on_stack = vec![false; nv];
    let mut comp = vec![UNVISITED; nv];
    let mut stack: Vec<u32> = Vec::new();
    let mut next_index = 0u32;
    let mut next_comp = 0u32;
    // call stack of (vertex, position in its out-edge list)
    let mut calls: Vec<(u32, u32)> = Vec::new();
    for root in 0..nv {
        if index[root] != UNVISITED {
            continue;
        }
        calls.push((root as u32, 0));
        index[root] = next_index;
        low[root] = next_index;
        next_index += 1;
        stack.push(root as u32);
        on_stack[root] = true;
        while let Some(&(v, pos0)) = calls.last() {
            let v = v as usize;
            let edges = net.out_edges(v);
            let mut pos = pos0 as usize;
            let mut child = None;
            while pos < edges.len() {
                let e = edges[pos] as usize;
                pos += 1;
                if !usable(net.edge_flags[e]) {
                    continue;
                }
                let w = net.edge_to(e);
                if index[w] == UNVISITED {
                    child = Some(w);
                    break;
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            }
            calls.last_mut().expect("call stack").1 = pos as u32;
            if let Some(w) = child {
                index[w] = next_index;
                low[w] = next_index;
                next_index += 1;
                stack.push(w as u32);
                on_stack[w] = true;
                calls.push((w as u32, 0));
                continue;
            }
            calls.pop();
            if let Some(&(p, _)) = calls.last() {
                let p = p as usize;
                low[p] = low[p].min(low[v]);
            }
            if low[v] == index[v] {
                loop {
                    let w = stack.pop().expect("Tarjan stack underflow") as usize;
                    on_stack[w] = false;
                    comp[w] = next_comp;
                    if w == v {
                        break;
                    }
                }
                next_comp += 1;
            }
        }
    }
    comp
}

#[cfg(test)]
mod tests;
