// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The street network in a saved network: three sections (the arrays of
//! vertices and edges, the spatial index, and the turn restrictions with
//! the slope factors), written and read here.
//!
//! Saved as they are: the vertices, the edge pairs with their geometry,
//! the spatial index (its cells keep the order in which edges were split
//! while building, which the arrays alone do not give back), the turn
//! restrictions, the slope factors and the warnings of the elevation
//! raster. Made again when reading, from the saved arrays and exactly as
//! the build makes them: the lists of edges leaving and entering each
//! vertex and the list of the edges on which a restriction starts. Not
//! saved: the contraction hierarchies and grid links kept by earlier
//! calls, which a loaded network makes again when it first needs them.

use super::{StreetNetwork, TurnRestriction};
use crate::saved::columns::Columns;
use crate::saved::io::{all_below, Read, Sink, Source};

/// The section of vertices and edges.
pub(crate) fn save_arrays(net: &StreetNetwork, to: &mut Sink) {
    to.vec(&net.v_lat);
    to.vec(&net.v_lon);
    to.vec(&net.v_flags);
    to.vec(&net.pair_from);
    to.vec(&net.pair_to);
    to.vec(&net.pair_length_mm);
    to.vec(&net.pair_way);
    to.vec(&net.pair_class);
    to.bool(net.envelope.is_some());
    let (a, b, c, d) = net.envelope.unwrap_or_default();
    to.vec(&[a, b, c, d]);
    to.column(net.pair_geom.len(), net.pair_geom.iter().map(|g| g.0));
    to.column(net.pair_geom.len(), net.pair_geom.iter().map(|g| g.1));
    to.column(net.geom.len(), net.geom.iter().map(|g| g.0));
    to.column(net.geom.len(), net.geom.iter().map(|g| g.1));
    to.vec(&net.pair_in_brad);
    to.vec(&net.pair_out_brad);
    to.vec(&net.edge_flags);
    to.vec(&net.edge_speed_cms);
}

/// The section of the spatial index.
pub(crate) fn save_index(net: &StreetNetwork, to: &mut Sink) {
    net.index.save(to);
}

/// The section of turn restrictions and elevation.
pub(crate) fn save_rules(net: &StreetNetwork, to: &mut Sink) {
    for list in [&net.restrictions, &net.reverse_restrictions] {
        let n = list.len();
        to.column(n, list.iter().map(|r| r.relation));
        to.bools(n, list.iter().map(|r| r.only));
        to.column(n, list.iter().map(|r| r.from_edge));
        to.column(n, list.iter().map(|r| r.to_edge));
        to.offsets(n, list.iter().map(|r| r.via_edges.len()));
        let via = list.iter().map(|r| r.via_edges.len()).sum();
        to.column(via, list.iter().flat_map(|r| r.via_edges.iter().copied()));
    }
    to.vec(net.elevation.name().as_bytes());
    to.vec(&net.edge_slope);
    let w = &net.elevation_warnings;
    to.strings(w.len(), w.iter().map(String::as_str));
}

/// What the first section holds, until the other two are read.
pub(crate) struct Arrays {
    v_lat: Vec<i32>,
    v_lon: Vec<i32>,
    v_flags: Vec<u8>,
    pair_from: Vec<u32>,
    pair_to: Vec<u32>,
    pair_length_mm: Vec<i32>,
    pair_way: Vec<i64>,
    pair_class: Vec<u8>,
    envelope: Option<(i32, i32, i32, i32)>,
    pair_geom: Vec<(u32, u32)>,
    geom: Vec<(i32, i32)>,
    pair_in_brad: Vec<i8>,
    pair_out_brad: Vec<i8>,
    edge_flags: Vec<u32>,
    edge_speed_cms: Vec<i16>,
}

impl Arrays {
    pub(crate) fn n_pairs(&self) -> usize {
        self.pair_from.len()
    }
}

/// Read the section of vertices and edges: an error unless the arrays
/// have the lengths that go together and every edge joins two vertices
/// that exist and has its geometry inside the saved points.
pub(crate) fn load_arrays(from: &mut Columns) -> Read<Arrays> {
    let v_lat: Vec<i32> = from.vec()?;
    let nv = v_lat.len();
    // vertices are also held as `i32` (the vertex of a stop) and `u32`
    if nv > i32::MAX as usize {
        return Err(format!("streets: {nv} vertices"));
    }
    let v_lon = from.vec_of(nv, "vertex longitudes")?;
    let v_flags = from.vec_of(nv, "vertex flags")?;
    let pair_from: Vec<u32> = from.vec()?;
    let np = pair_from.len();
    if np > (u32::MAX / 2) as usize {
        return Err(format!("streets: {np} edge pairs"));
    }
    let pair_to: Vec<u32> = from.vec_of(np, "edge ends")?;
    all_below(&pair_from, nv, "edge starts")?;
    all_below(&pair_to, nv, "edge ends")?;
    let pair_length_mm: Vec<i32> = from.vec_of(np, "edge lengths")?;
    if pair_length_mm.iter().any(|&l| l < 0) {
        return Err("edge lengths: a negative length".to_string());
    }
    let pair_way = from.vec_of(np, "edge ways")?;
    let pair_class = from.vec_of(np, "edge classes")?;
    let has_envelope = from.bool()?;
    let e: Vec<i32> = from.vec_of(4, "envelope")?;
    let envelope = has_envelope.then_some((e[0], e[1], e[2], e[3]));
    let pair_geom: Vec<(u32, u32)> = from.pairs(Some(np), "edge geometry")?;
    let geom: Vec<(i32, i32)> = from.pairs(None, "edge geometry points")?;
    if pair_geom.iter().any(|(a, b)| a > b) {
        return Err("edge geometry: a range that ends before it starts".to_string());
    }
    if let Some((_, end)) = pair_geom.iter().find(|&&(_, v)| v as usize > geom.len()) {
        return Err(format!("edge geometry: index {end} of {}", geom.len() + 1));
    }
    // Differences of coordinates are taken in 32 bits. Check the range
    // across vertices and intermediate points in each dimension.
    fn check_span(points: impl Iterator<Item = i32>, what: &str) -> Read<()> {
        let (lo, hi) = points.fold((i32::MAX, i32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        if i64::from(hi) - i64::from(lo) > i64::from(i32::MAX) {
            return Err(format!("streets: {what} more than 2^31 units apart"));
        }
        Ok(())
    }
    check_span(
        v_lat.iter().copied().chain(geom.iter().map(|p| p.0)),
        "latitudes",
    )?;
    check_span(
        v_lon.iter().copied().chain(geom.iter().map(|p| p.1)),
        "longitudes",
    )?;
    let pair_in_brad = from.vec_of(np, "edge bearings")?;
    let pair_out_brad = from.vec_of(np, "edge bearings")?;
    let edge_flags: Vec<u32> = from.vec_of(2 * np, "edge flags")?;
    let edge_speed_cms: Vec<i16> = from.vec_of(2 * np, "edge speeds")?;
    // a car's time on an edge is its length over its speed
    let open_to_cars = |e: usize| edge_flags[e] & super::flags::ALLOWS_CAR != 0;
    if (0..2 * np).any(|e| open_to_cars(e) && edge_speed_cms[e] <= 0) {
        return Err("edge speeds: a speed of 0 or less on an edge open to cars".to_string());
    }
    Ok(Arrays {
        v_lat,
        v_lon,
        v_flags,
        pair_from,
        pair_to,
        pair_length_mm,
        pair_way,
        pair_class,
        envelope,
        pair_geom,
        geom,
        pair_in_brad,
        pair_out_brad,
        edge_flags,
        edge_speed_cms,
    })
}

/// Read the section of the spatial index of a network of `n_pairs` pairs.
pub(crate) fn load_index(from: &mut Source, n_pairs: usize) -> Read<super::link::EdgeIndex> {
    let index = super::link::EdgeIndex::load(from, n_pairs)?;
    from.end()?;
    Ok(index)
}

fn load_restrictions(from: &mut Source, n_edges: usize) -> Read<Vec<TurnRestriction>> {
    let relation: Vec<i64> = from.vec()?;
    let n = relation.len();
    let only = from.bools(n, "turn restrictions")?;
    let from_edge: Vec<u32> = from.vec_of(n, "turn restrictions")?;
    let to_edge: Vec<u32> = from.vec_of(n, "turn restrictions")?;
    let off = from.offsets(n, "turn restrictions")?;
    let via: Vec<u32> = from.vec_of(off.total(), "turn restrictions")?;
    for edges in [&from_edge, &to_edge, &via] {
        all_below(edges, n_edges, "turn restrictions")?;
    }
    Ok((0..n)
        .map(|i| TurnRestriction {
            relation: relation[i],
            only: only[i],
            from_edge: from_edge[i],
            via_edges: via[off.range(i)].to_vec(),
            to_edge: to_edge[i],
        })
        .collect())
}

/// Read the section of turn restrictions and elevation and put the
/// street network together.
pub(crate) fn load_network(
    arrays: Arrays,
    index: super::link::EdgeIndex,
    from: &mut Source,
) -> Read<StreetNetwork> {
    let n_edges = 2 * arrays.n_pairs();
    let restrictions = load_restrictions(from, n_edges)?;
    let reverse_restrictions = load_restrictions(from, n_edges)?;
    let name: Vec<u8> = from.vec()?;
    let elevation = std::str::from_utf8(&name)
        .ok()
        // the names as written, not in any case
        .and_then(|n| crate::Elevation::from_name(n).filter(|e| e.name() == n))
        .ok_or("an elevation model this version does not know")?;
    let edge_slope: Vec<f32> = from.vec()?;
    if !edge_slope.is_empty() && edge_slope.len() != n_edges {
        return Err(format!(
            "slope factors: {} values for {n_edges} edges",
            edge_slope.len()
        ));
    }
    let elevation_warnings = from.strings_any("elevation warnings")?;
    from.end()?;
    // as `restrictions::apply_turn_restrictions` lists them
    let mut restriction_starts: Vec<(u32, u32)> = restrictions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.from_edge, i as u32))
        .collect();
    restriction_starts.sort_unstable();
    let Arrays {
        v_lat,
        v_lon,
        v_flags,
        pair_from,
        pair_to,
        pair_length_mm,
        pair_way,
        pair_class,
        envelope,
        pair_geom,
        geom,
        pair_in_brad,
        pair_out_brad,
        edge_flags,
        edge_speed_cms,
    } = arrays;
    // Every field by name: a field added to the network and not saved
    // does not compile here.
    let mut net = StreetNetwork {
        station_clocks: Default::default(),
        has_station_edges: edge_flags.iter().any(|f| f & super::flags::PATHWAY != 0),
        v_lat,
        v_lon,
        v_flags,
        pair_from,
        pair_to,
        pair_length_mm,
        pair_way,
        pair_class,
        envelope,
        pair_geom,
        geom,
        pair_in_brad,
        pair_out_brad,
        edge_flags,
        edge_speed_cms,
        out_offsets: Vec::new(),
        out_edges: Vec::new(),
        index,
        restrictions,
        reverse_restrictions,
        restriction_starts,
        elevation,
        edge_slope,
        elevation_warnings,
        hierarchies: Default::default(),
        grid_links: Default::default(),
        // derived from the arrays on first use, as in a built network
        car_bound: Default::default(),
    };
    // (a network of nothing, which no build gives, has no lists at all)
    if net.n_vertices() > 0 {
        super::build::build_adjacency(&mut net);
    }
    Ok(net)
}
