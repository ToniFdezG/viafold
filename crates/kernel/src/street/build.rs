// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Building a [`StreetNetwork`] from an OpenStreetMap PBF extract, following
//! R5 7.6 `StreetLayer.loadFromOsm`.

use super::flags::*;
use super::geom::{
    first_last_angles, haversine_m, node_fixed, radians_to_brads, vertex_fixed, FIXED_FACTOR,
};
use super::labels::{
    car_speed_ms, is_way_routable, label_lts, linkable, lts_of, permissions, speed_to_cms, tag,
};
use super::vertex_flags::*;
use super::{link, profile::obstruction, AccessProfile, StreetNetwork};
use crate::osm::pbf::{read_pbf, Extract, PbfError, ReadOptions, Way};
use crate::NetworkError;

/// Smallest strongly connected component kept per mode (R5 `MIN_SUBGRAPH_SIZE`).
pub const MIN_SUBGRAPH_SIZE: usize = 40;

/// Options for [`build_network`](crate::build_network) and [`build_from_dir`](crate::build_from_dir).
/// Fill it in by changing the fields of [`BuildOptions::default()`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct BuildOptions {
    /// Pedestrian and scheduled transit access rules, shared by every search.
    pub profile: AccessProfile,
    /// Worker threads for reading the PBF; 0 (the default) means all cores,
    /// and more than the cores available are not used.
    pub n_threads: usize,
    /// Build the transit layer even from GTFS feeds with errors of
    /// priority `HIGH`. By default (`false`) each feed is first checked as
    /// [`gtfs_errors`](crate::gtfs_errors) checks it, and
    /// the build fails when any feed has an error
    /// of priority `HIGH`, or is one gtfs-lib fails to load at all (see
    /// [`NetworkError::high_priority_gtfs_errors`](crate::NetworkError::high_priority_gtfs_errors)).
    /// With `true` the feeds are not checked: peabiru builds what it can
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
    build_network_from_bytes(path, &bytes, opts).map(|x| x.0)
}

/// [`build_network`] from the bytes of a `.pbf` file; errors name the
/// file `name`.
pub(crate) fn build_network_from_bytes(
    name: &std::path::Path,
    bytes: &[u8],
    opts: &BuildOptions,
) -> Result<(StreetNetwork, super::stations::Stations), NetworkError> {
    let in_file = |error| {
        NetworkError::osm(PbfError::InFile {
            path: name.to_path_buf(),
            error: Box::new(error),
        })
    };
    let not_building = |t: &[(&str, &str)]| !t.iter().any(|(k, _)| *k == "building");
    let node_tags = |t: &[(&str, &str)]| {
        t.iter().any(|(k, _)| {
            matches!(*k, "entrance" | "access" | "highway" | "crossing")
                || (opts.profile != AccessProfile::Standard
                    && matches!(*k, "barrier" | "kerb" | "wheelchair"))
        })
    };
    let park_ride = |t: &[(&str, &str)]| {
        t.iter()
            .any(|(k, v)| *k == "park_ride" && super::parkride::is_park_and_ride_value(v))
    };
    // Routable ways become edges; park-and-ride ways (routable or not) are
    // linked to the streets afterwards.
    let ways = |t: &[(&str, &str)]| is_way_routable(t) || park_ride(t);
    let read = ReadOptions {
        way_filter: &ways,
        relation_filter: Some(&super::restrictions::is_restriction),
        node_tag_filter: Some(&node_tags),
        ref_count_filter: Some(&not_building),
        poi_filter: Some(&|tags| park_ride(tags) || super::stations::metro(tags)),
        n_threads: opts.n_threads,
    };
    let mut ex = read_pbf(bytes, &read).map_err(in_file)?;
    let mut stations = super::stations::Stations::default();
    // Only actual park-and-ride nodes can reach the parking linker.
    ex.pois.retain(|(id, lat, lon, tags)| {
        stations.add(*id, *lat, *lon, tags);
        tags.get("park_ride")
            .is_some_and(super::parkride::is_park_and_ride_value)
    });
    let net = network_from_extract(ex, opts.profile);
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
        if w.tags.0.iter().any(|(k, _)| k == "building") {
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
    /// R5 fixed coordinates of every extract node.
    node_lat: Vec<i32>,
    node_lon: Vec<i32>,
    /// Vertex currently mapped to each extract node, or `u32::MAX`.
    vertex_of: Vec<u32>,
    impassable: Vec<bool>,
    // Empty for the default profile. Otherwise every source node is
    // checked, including those inside a single edge's geometry.
    obstacles: Vec<bool>,
    signal: Vec<bool>,
    walk_signal: Vec<bool>,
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
pub fn network_from_extract(mut ex: Extract, profile: AccessProfile) -> StreetNetwork {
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
    ex.ways.sort_by_key(|w| w.id); // R5 iterates ways in ascending id
    let mut impassable = vec![false; n];
    let mut signal = vec![false; n];
    let mut walk_signal = vec![false; n];
    let mut obstacles = if profile == AccessProfile::Standard {
        Vec::new()
    } else {
        vec![false; n]
    };
    for (id, tags) in &ex.node_tags {
        if let Some(i) = ex.node_index(*id) {
            let t = &tags.0;
            walk_signal[i] = tag(t, "crossing") == Some("traffic_signals");
            signal[i] = tag(t, "highway") == Some("traffic_signals");
            impassable[i] = is_impassable(t);
            if !obstacles.is_empty() {
                obstacles[i] = obstruction(t);
            }
        }
    }
    let node_lat = ex
        .lat
        .iter()
        .map(|&v| if v == i32::MIN { v } else { node_fixed(v) })
        .collect();
    let node_lon = ex
        .lon
        .iter()
        .map(|&v| if v == i32::MIN { v } else { node_fixed(v) })
        .collect();
    let mut b = Builder {
        ex: &ex,
        node_lat,
        node_lon,
        vertex_of: vec![u32::MAX; n],
        impassable,
        obstacles,
        signal,
        walk_signal,
        net: StreetNetwork::default(),
    };
    fn borrowed(w: &Way) -> Vec<(&str, &str)> {
        w.tags
            .0
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect()
    }
    for w in &ex.ways {
        if is_way_routable(&borrowed(w)) {
            b.add_way(w);
        }
    }
    let vertex_of = std::mem::take(&mut b.vertex_of);
    let (node_lat, node_lon) = (
        std::mem::take(&mut b.node_lat),
        std::mem::take(&mut b.node_lon),
    );
    let mut net = b.net;
    build_adjacency(&mut net);
    apply_intersection_lts(&mut net);
    for (mode_flag, walk_counts) in [
        (ALLOWS_CAR, false),
        (ALLOWS_PEDESTRIAN, false),
        (ALLOWS_BIKE, true),
    ] {
        prune_islands(&mut net, mode_flag, walk_counts);
    }
    net.index = link::EdgeIndex::build(&net);

    // Park-and-ride: areas (ways, in id order) then nodes (in id order).
    let is_pr_way = |w: &Way| {
        w.tags
            .get("park_ride")
            .is_some_and(super::parkride::is_park_and_ride_value)
    };
    let areas: Vec<Vec<(i32, i32)>> = ex
        .ways
        .iter()
        .filter(|w| is_pr_way(w))
        .filter_map(|w| {
            // R5 cannot handle a park-and-ride way with a missing node; skip it
            w.nodes
                .iter()
                .map(|&id| {
                    ex.node_index(id)
                        .filter(|&i| node_lat[i] != i32::MIN)
                        .map(|i| (node_lat[i], node_lon[i]))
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

/// R5 `isImpassable` (step-free routing off).
fn is_impassable(t: &[(String, String)]) -> bool {
    if t.is_empty() {
        return false;
    }
    if tag(t, "entrance") == Some("emergency") {
        return true;
    }
    if tag(t, "access") == Some("no") {
        let null_or_no = |k: &str| matches!(tag(t, k), None | Some("no"));
        return null_or_no("foot") && null_or_no("bicycle");
    }
    false
}

// R5 street classes plus an internal code for fixed stairs. Treat an
// unrecognized conveying value conservatively as a possible escalator.
fn way_class(tags: &[(String, String)]) -> u8 {
    match tag(tags, "highway") {
        Some("motorway") => 0,
        Some("primary") => 1,
        Some("secondary") => 2,
        Some("tertiary") => 3,
        Some("steps") if matches!(tag(tags, "conveying"), None | Some("no")) => super::STEPS,
        _ => 4,
    }
}

impl Builder<'_> {
    fn node(&self, id: i64) -> Option<usize> {
        self.ex
            .node_index(id)
            .filter(|&i| self.node_lat[i] != i32::MIN)
    }

    /// R5 `getVertexIndexForOsmNode`: one vertex per node, except that an
    /// impassable node gets a fresh vertex at every reference.
    fn vertex(&mut self, i: usize) -> u32 {
        let v = self.vertex_of[i];
        if v != u32::MAX && self.net.v_flags[v as usize] & IMPASSABLE == 0 {
            return v;
        }
        let v = self.net.v_lat.len() as u32;
        self.net.v_lat.push(vertex_fixed(self.node_lat[i]));
        self.net.v_lon.push(vertex_fixed(self.node_lon[i]));
        let mut f = 0;
        if self.walk_signal[i] {
            f |= WALK_SIGNAL;
        }
        if self.signal[i] {
            f |= TRAFFIC_SIGNAL;
        }
        if self.impassable[i] {
            f |= IMPASSABLE;
        }
        self.net.v_flags.push(f);
        self.vertex_of[i] = v;
        v
    }

    fn add_way(&mut self, w: &Way) {
        let mut begin = 0usize;
        for n in 1..w.nodes.len() {
            let Some(i) = self.node(w.nodes[n]) else {
                break; // R5 bails out of a way with an undefined node
            };
            let intersection = self.ex.ref_counts[i] >= 2;
            let last = n == w.nodes.len() - 1;
            if intersection || last || self.impassable[i] {
                self.make_edge_pair(w, begin, n);
                begin = n;
            }
        }
    }

    fn make_edge_pair(&mut self, w: &Way, begin: usize, end: usize) {
        // R5 grows the street layer's envelope with every node of the
        // segment, up to the first undefined one, before any check can
        // drop the segment.
        for &id in &w.nodes[begin..=end] {
            let Some(i) = self.node(id) else { break };
            let (lat, lon) = (self.node_lat[i], self.node_lon[i]);
            let env = self.net.envelope.get_or_insert((lat, lat, lon, lon));
            env.0 = env.0.min(lat);
            env.1 = env.1.max(lat);
            env.2 = env.2.min(lon);
            env.3 = env.3.max(lon);
        }
        // Vertices are created first, even if the segment is dropped below.
        let (n0, n1) = (self.node(w.nodes[begin]), self.node(w.nodes[end]));
        let (Some(i0), Some(i1)) = (n0, n1) else {
            for i in [n0, n1].into_iter().flatten() {
                self.vertex(i);
            }
            return;
        };
        let v0 = self.vertex(i0);
        let v1 = self.vertex(i1);
        let mut idx = Vec::with_capacity(end - begin + 1);
        for &id in &w.nodes[begin..=end] {
            match self.node(id) {
                Some(i) => idx.push(i),
                None => return,
            }
        }
        let deg = |fixed: i32| f64::from(fixed) / FIXED_FACTOR;
        let mut length_m = 0.0;
        for p in idx.windows(2) {
            length_m += haversine_m(
                deg(self.node_lat[p[0]]),
                deg(self.node_lon[p[0]]),
                deg(self.node_lat[p[1]]),
                deg(self.node_lon[p[1]]),
            );
        }
        if length_m * 1000.0 > f64::from(i32::MAX) {
            return;
        }
        let length_mm = (length_m * 1000.0) as i32;

        let tags = &w.tags.0;
        let fwd_speed = speed_to_cms(car_speed_ms(tags, false));
        let bwd_speed = speed_to_cms(car_speed_ms(tags, true));
        let (mut fwd, mut bwd) = permissions(tags);
        if !self.obstacles.is_empty()
            && (obstruction(tags) || idx.iter().any(|&i| self.obstacles[i]))
        {
            let keep = !(ALLOWS_PEDESTRIAN | NO_THRU_TRAFFIC_PEDESTRIAN);
            fwd &= keep;
            bwd &= keep;
        }
        if (fwd | bwd) & ALL_PERMISSIONS == 0 {
            return;
        }
        label_lts(tags, &mut fwd, &mut bwd);
        if linkable(tags) {
            fwd |= LINKABLE;
            bwd |= LINKABLE;
        }
        // TypeOfEdgeLabeler
        if tag(tags, "junction") == Some("roundabout") {
            fwd |= ROUNDABOUT;
            bwd |= ROUNDABOUT;
        }

        let net = &mut self.net;
        net.pair_from.push(v0);
        net.pair_to.push(v1);
        net.pair_length_mm.push(length_mm);
        net.pair_way.push(w.id);
        net.pair_class.push(way_class(tags));
        let start = net.geom.len() as u32;
        for &i in &idx[1..idx.len() - 1] {
            net.geom.push((self.node_lat[i], self.node_lon[i]));
        }
        net.pair_geom.push((start, net.geom.len() as u32));

        // Angles use the vertex coordinates at the ends and the node
        // coordinates in between (R5 getGeometry), as (lon, lat) degrees.
        let mut pts = Vec::with_capacity(idx.len());
        pts.push((deg(net.v_lon[v0 as usize]), deg(net.v_lat[v0 as usize])));
        for &i in &idx[1..idx.len() - 1] {
            pts.push((deg(self.node_lon[i]), deg(self.node_lat[i])));
        }
        pts.push((deg(net.v_lon[v1 as usize]), deg(net.v_lat[v1 as usize])));
        let (first, last) = first_last_angles(&pts);
        net.pair_in_brad.push(radians_to_brads(first));
        net.pair_out_brad.push(radians_to_brads(last));

        net.edge_flags.push(fwd);
        net.edge_flags.push(bwd);
        net.edge_speed_cms.push(fwd_speed);
        net.edge_speed_cms.push(bwd_speed);
    }
}

pub(crate) fn build_adjacency(net: &mut StreetNetwork) {
    let nv = net.n_vertices();
    let ne = net.n_edges();
    let mut offsets = std::mem::take(&mut net.out_offsets);
    offsets.clear();
    offsets.resize(nv + 1, 0);
    for e in 0..ne {
        offsets[net.edge_from(e) + 1] += 1;
    }
    for i in 1..=nv {
        offsets[i] += offsets[i - 1];
    }
    // Count backwards from the end of each row. Filling edges in reverse
    // order leaves ascending IDs and turns the row ends into row starts,
    // with no per-vertex cursor copy. Reuse storage after street splits.
    let mut edges = std::mem::take(&mut net.out_edges);
    edges.resize(ne, 0);
    for e in (0..ne).rev() {
        let cursor = &mut offsets[net.edge_from(e) + 1];
        *cursor -= 1;
        edges[*cursor as usize] = e as u32;
    }
    offsets.copy_within(1.., 0);
    offsets[nv] = ne as u32;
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
mod tests {
    use super::*;
    #[test]
    fn only_fixed_stairs_receive_the_extra_time() {
        let mut tags = vec![("highway".into(), "steps".into())];
        assert_eq!(way_class(&tags), super::super::STEPS);
        tags.push(("conveying".into(), "no".into()));
        assert_eq!(way_class(&tags), super::super::STEPS);
        for value in ["yes", "forward", "backward", "reversible", "unknown"] {
            tags[1].1 = value.into();
            assert_eq!(way_class(&tags), 4);
        }
        tags[0].1 = "footway".into();
        tags.pop();
        assert_eq!(way_class(&tags), 4);
    }

    fn check_rows(net: &StreetNetwork) {
        let n = net.n_vertices();
        assert_eq!(net.out_offsets.len(), n + 1);
        assert_eq!(net.out_edges.len(), net.n_edges());
        for v in 0..n {
            let expected = |reverse| {
                (0..net.n_edges())
                    .filter(|&e| {
                        if reverse {
                            net.edge_to(e) == v
                        } else {
                            net.edge_from(e) == v
                        }
                    })
                    .map(|e| e as u32)
                    .collect::<Vec<_>>()
            };
            assert_eq!(net.out_edges(v), expected(false));
            assert_eq!(net.in_edges(v).collect::<Vec<_>>(), expected(true));
            for reverse in [false, true] {
                let edges = net.edges(v, reverse);
                assert_eq!(edges.len(), expected(reverse).len());
                assert_eq!(edges.collect::<Vec<_>>(), expected(reverse));
            }
        }
    }

    #[test]
    fn both_orders_match_independently_indexed_edges_after_rebuilds() {
        let mut net = StreetNetwork::default();
        build_adjacency(&mut net);
        check_rows(&net);
        net.v_lat.resize(23, 0);
        // Include parallel edges, asymmetric access masks, isolated
        // vertices, consecutive self-loops and repeated street splits.
        let mut seed = 103u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % 21
        };
        for pairs in [0, 1, 7, 80, 900] {
            for i in 0..pairs {
                let v = next();
                net.pair_from.push(v);
                net.pair_to.push(if i % 7 < 2 { v } else { next() });
                net.edge_flags.extend([ALLOWS_CAR, ALLOWS_PEDESTRIAN]);
            }
            build_adjacency(&mut net);
            check_rows(&net);
        }
        let v = net.pair_from[0] as usize;
        let before = net.in_edges(v).collect::<Vec<_>>();
        net.pair_to[0] = 22;
        // The turn compiler can see an old adjacency just after a split.
        assert_eq!(net.in_edges(v).collect::<Vec<_>>(), before);
        build_adjacency(&mut net);
        check_rows(&net);
    }
}
