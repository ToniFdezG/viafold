// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Convert way and node tags into the values the street builder consumes.
//! Each PBF worker borrows its block's string table. No way tag text
//! survives compilation. Points of interest and relations still need tags.
use crate::osm::pbf::tag;
use crate::street::{
    flags::*,
    labels::{car_speed_ms, is_way_routable, label_lts, linkable, permissions, speed_to_cms},
    parkride::is_park_and_ride_value,
    profile::obstruction,
    vertex_flags::*,
    AccessProfile, STEPS,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct NodeData {
    pub(super) flags: u8,
    restrictions: u8,
}

impl NodeData {
    const STEP_FREE: u8 = 1;
    const BOUNDARY: u8 = 2;

    pub(super) fn blocked(self) -> bool {
        self.restrictions & Self::STEP_FREE != 0
    }

    pub(super) fn blocks_boundary(self) -> bool {
        self.restrictions & Self::BOUNDARY != 0
    }

    pub(super) fn with_boundary(tags: &[(&str, &str)], profile: AccessProfile) -> Option<Self> {
        let data = Self::compile(tags, profile);
        if super::areas::permitted(tags, profile) {
            return data;
        }
        let mut node = data.unwrap_or_default();
        node.restrictions |= Self::BOUNDARY;
        Some(node)
    }

    pub(super) fn compile(tags: &[(&str, &str)], profile: AccessProfile) -> Option<Self> {
        let accessible = profile != AccessProfile::Standard;
        // A later occurrence of a node may clear earlier flags. Preserve
        // every tag set previously accepted by the node filter, even zero.
        if !tags.iter().any(|(key, _)| {
            matches!(*key, "entrance" | "access" | "highway" | "crossing")
                || (accessible && matches!(*key, "barrier" | "kerb" | "wheelchair"))
        }) {
            return None;
        }
        let mut flags = 0;
        if tag(tags, "crossing") == Some("traffic_signals") {
            flags |= WALK_SIGNAL;
        }
        if tag(tags, "highway") == Some("traffic_signals") {
            flags |= TRAFFIC_SIGNAL;
        }
        if is_impassable(tags) {
            flags |= IMPASSABLE;
        }
        Some(Self {
            flags,
            restrictions: if accessible && obstruction(tags) {
                Self::STEP_FREE
            } else {
                0
            },
        })
    }
}

/// All segments inherit the direction, stress and speed of their way.
/// Geometry, intersection flags and node barriers are still per segment.
#[derive(Clone, Copy, Default)]
pub(crate) struct WayData {
    pub(super) forward: u32,
    pub(super) backward: u32,
    pub(super) forward_cms: i16,
    pub(super) backward_cms: i16,
    pub(super) class: u8,
    pub(super) parking: bool,
    pub(super) building: bool,
    pub(super) routable: bool,
    pub(super) boundary_allowed: bool,
    pub(super) blocked: bool,
}

pub(super) fn park_ride(tags: &[(&str, &str)]) -> bool {
    tags.iter()
        .any(|&(k, v)| k == "park_ride" && is_park_and_ride_value(v))
}

impl WayData {
    pub(super) fn compile(tags: &[(&str, &str)], profile: AccessProfile) -> Option<Self> {
        let routable = is_way_routable(tags);
        if !routable && !park_ride(tags) {
            return None;
        }
        let mut data = Self {
            routable,
            parking: tag(tags, "park_ride").is_some_and(is_park_and_ride_value),
            building: tag(tags, "building").is_some(),
            ..Self::default()
        };
        if !routable {
            return Some(data);
        }
        data.blocked = profile != AccessProfile::Standard && obstruction(tags);
        data.class = way_class(tags);
        data.forward_cms = speed_to_cms(car_speed_ms(tags, false));
        data.backward_cms = speed_to_cms(car_speed_ms(tags, true));
        let (mut fwd, mut bwd) = permissions(tags);
        // Initial LTS uses car permissions. Removing pedestrian flags for
        // individual barriers later cannot change the car classification.
        label_lts(tags, &mut fwd, &mut bwd);
        if linkable(tags) {
            fwd |= LINKABLE;
            bwd |= LINKABLE;
        }
        if tag(tags, "junction") == Some("roundabout") {
            fwd |= ROUNDABOUT;
            bwd |= ROUNDABOUT;
        }
        data.forward = fwd;
        data.backward = bwd;
        Some(data)
    }
}

/// R5 `isImpassable` (step-free routing off).
fn is_impassable(t: &[(&str, &str)]) -> bool {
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
fn way_class(tags: &[(&str, &str)]) -> u8 {
    match tag(tags, "highway") {
        Some("motorway") => 0,
        Some("primary") => 1,
        Some("secondary") => 2,
        Some("tertiary") => 3,
        Some("steps") if matches!(tag(tags, "conveying"), None | Some("no")) => STEPS,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_and_parking_flags_do_not_change_directional_access() {
        let tags = [
            ("highway", "primary"),
            ("junction", "roundabout"),
            ("cycleway", "opposite_lane"),
            ("lts", "2"),
            ("tunnel", "yes"),
            ("park_ride", "yes"),
        ];
        let way = WayData::compile(&tags, AccessProfile::Standard).unwrap();
        assert!(way.routable && way.parking);
        assert_ne!(way.forward & ALLOWS_CAR, 0);
        assert_eq!(way.backward & ALLOWS_CAR, 0);
        for f in [way.forward, way.backward] {
            assert_ne!(f & ROUNDABOUT, 0);
            assert_ne!(f & ALLOWS_BIKE, 0);
            assert_ne!(f & BIKE_LTS_EXPLICIT, 0);
            assert_ne!(f & BIKE_LTS_2, 0);
            assert_eq!(f & LINKABLE, 0);
        }
        let area = WayData::compile(
            &[("park_ride", "yes"), ("building", "yes")],
            AccessProfile::Standard,
        )
        .unwrap();
        assert!(area.parking && area.building && !area.routable);
        assert!(WayData::compile(&[("park_ride", "NO")], AccessProfile::Standard).is_none());
    }

    #[test]
    fn a_repeated_node_may_clear_flags_and_barriers() {
        let wheelchair = AccessProfile::Wheelchair;
        let tags = [
            ("access", "no"),
            ("kerb", "raised"),
            ("highway", "traffic_signals"),
            ("crossing", "traffic_signals"),
        ];
        let node = NodeData::compile(&tags, wheelchair).unwrap();
        assert_eq!(node.flags, WALK_SIGNAL | TRAFFIC_SIGNAL | IMPASSABLE);
        assert!(node.blocked());
        assert!(!NodeData::compile(&tags, AccessProfile::Standard)
            .unwrap()
            .blocked());
        let cleared = NodeData::compile(
            &[
                ("highway", "crossing"),
                ("access", "no"),
                ("bicycle", "yes"),
            ],
            wheelchair,
        )
        .unwrap();
        assert_eq!(cleared.flags, 0);
        assert!(!cleared.blocked());
        assert!(NodeData::compile(&[("name", "Station")], wheelchair).is_none());
    }

    #[test]
    fn only_fixed_stairs_receive_the_extra_time() {
        let mut tags = vec![("highway", "steps")];
        assert_eq!(way_class(&tags), STEPS);
        tags.push(("conveying", "no"));
        assert_eq!(way_class(&tags), STEPS);
        for value in ["yes", "forward", "backward", "reversible", "unknown"] {
            tags[1].1 = value;
            assert_eq!(way_class(&tags), 4);
        }
        tags[0].1 = "footway";
        tags.pop();
        assert_eq!(way_class(&tags), 4);
    }
}
