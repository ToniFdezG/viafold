//! A conservative extent for the direct-walk test. Four coordinate
//! extrema and one edge ID suffice regardless of access-tree size.
use super::super::{Mode, Router, Split, StreetNetwork};

#[derive(Clone, Copy)]
pub(super) struct WalkArea {
    edge: u32,
    min_lat: i32,
    max_lat: i32,
    min_lon: i32,
    max_lon: i32,
}

impl WalkArea {
    pub(super) fn from_access(access: &Router, limit: i32) -> Option<Self> {
        // A replay contains only paths ending at stops. Their bounding
        // box can be too small to exclude a direct walk safely.
        if access.mode != Mode::Walk || access.time_limit <= limit || access.replayed() {
            return None;
        }
        let edge = access.origin_split?.edge;
        let mut area = Self {
            edge,
            min_lat: i32::MAX,
            max_lat: i32::MIN,
            min_lon: i32::MAX,
            max_lon: i32::MIN,
        };
        // Include both partial-edge seeds and all accepted states, even
        // those far from stops. Extra vertices only cause extra searches.
        let net = access.net;
        for state in &access.states {
            let v = state.vertex as usize;
            area.min_lat = area.min_lat.min(net.v_lat[v]);
            area.max_lat = area.max_lat.max(net.v_lat[v]);
            area.min_lon = area.min_lon.min(net.v_lon[v]);
            area.max_lon = area.max_lon.max(net.v_lon[v]);
        }
        Some(area)
    }

    /// The traveler must reach an end of any other street segment.
    /// Use the actual graph vertices, never the projected point or
    /// assumed straight-line speeds. This also covers zero-length links.
    pub(super) fn possible(&self, net: &StreetNetwork, to: &Split) -> bool {
        let inside = |v: u32| {
            let i = v as usize;
            (self.min_lat..=self.max_lat).contains(&net.v_lat[i])
                && (self.min_lon..=self.max_lon).contains(&net.v_lon[i])
        };
        self.edge == to.edge || inside(to.vertex0) || inside(to.vertex1)
    }
}
