//! Dated vehicle operations and station geometry are independent. Pathway
//! endpoints use the same scoped stop indices as the timetable.
mod clock;
pub use clock::PathwayTiming;
pub(crate) use clock::{Clock, Rate};
mod compile;
mod route;
mod saved;
use super::layer::TransitLayer;
pub use route::{StationOptions, StationPath, StationStep};
use std::collections::BTreeMap;

// The two low bits retain effective wheelchair_boarding (0, 1 or 2).
pub(super) const INDOOR: u8 = 4;
const AREA_PARENT: u8 = 8;
const MAPPED: u8 = 16;
// Generic indoor nodes are never boarding or entrance declarations.
const GENERIC: u8 = 32;
const UNPLACED: u8 = 64;

#[derive(Clone, Debug)]
pub(super) struct Link {
    pub id: String,
    pub from: u32,
    pub to: u32,
    // Zero denotes an inferred connector for stop_access or a boarding area.
    pub mode: u8,
    pub both: bool,
    /// Preserve the source length for time calculations. Street distances
    /// and walking limits still use millimetres.
    pub length_m: f64,
    /// Absolute difference in GTFS level indices on an untimed lift.
    /// Zero if the stops lack distinct known levels.
    levels: f64,
    pub measured: bool,
    pub timed: bool,
    pub slope_known: bool,
    pub seconds: i32,
    steps: i32,
    slope: f64,
    width: f64,
    signs: [String; 2],
}

impl Link {
    pub(super) fn length_mm(&self) -> i32 {
        (self.length_m * 1000.).round() as i32
    }

    fn valid(&self) -> bool {
        self.from != self.to
            && (self.mode == 0) == self.id.is_empty()
            && self.mode <= 7
            && !(self.mode == 7 && self.both)
            && (0..=65535).contains(&self.seconds)
            && if self.timed {
                self.seconds > 0
            } else {
                self.seconds == 0
                    || (self.mode == 2 && self.steps.unsigned_abs() == self.seconds as u32)
                    || (matches!(self.mode, 6 | 7) && self.seconds == 1)
            }
            && self.length_m >= 0.
            && (self.length_m * 1000.).round() <= f64::from(i32::MAX)
            && (self.levels == 0.
                || (self.mode == 5
                    && !self.timed
                    && self.levels > 0.
                    && self.levels * 20. <= f64::from(i32::MAX - 90)))
            && self.slope.is_finite()
            && self.width.is_finite()
            && self.width >= 0.0
            && self.steps != i32::MIN
    }
    pub(super) fn step_free(&self) -> bool {
        !matches!(self.mode, 2 | 4) && self.steps == 0
    }

    fn duration(&self, speed_mms: i32) -> u32 {
        if self.seconds > 0 {
            self.seconds as u32
        } else {
            (self.length_mm() as u32).div_ceil(speed_mms as u32).max(1)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Paths {
    /// A graph read from version 7 has no original submillimetre
    /// lengths or lift levels. Preserve that provenance on re-save.
    pub(crate) legacy: bool,
    pub(crate) profile: crate::AccessProfile,
    pub(super) access: Vec<u8>,
    pub(super) links: Vec<Link>,
    // Index only the nodes that have pathways, keeping ordinary bus stops cheap.
    out: BTreeMap<u32, Vec<u32>>,
    // Sorted stop indices, shared with the layer and omitted from saved graphs.
    entrances: std::sync::OnceLock<Box<[u32]>>,
}

impl Paths {
    pub(super) fn area_parent(&self, s: u32) -> bool {
        self.access[s as usize] & AREA_PARENT != 0
    }
    fn push(&mut self, link: Link) -> Result<(), String> {
        if !link.valid() {
            return Err("invalid pathway attributes".into());
        }
        self.entrances.take();
        let key = u32::try_from(self.links.len())
            .ok()
            .and_then(|i| i.checked_mul(2))
            .ok_or("too many station paths")?;
        self.out.entry(link.from).or_default().push(key);
        if link.both {
            self.out.entry(link.to).or_default().push(key + 1);
        }
        self.links.push(link);
        Ok(())
    }

    fn positioned(&self, link: &Link) -> bool {
        (self.access[link.from as usize] | self.access[link.to as usize]) & UNPLACED == 0
    }

    fn distance_known(&self, link: &Link) -> bool {
        link.measured || self.positioned(link)
    }

    fn cost_known(&self, link: &Link) -> bool {
        link.mode == 0 || self.distance_known(link) || link.seconds > 0
    }

    pub(super) fn active(&self, link: &Link, step_free: bool) -> bool {
        if !self.cost_known(link) {
            return false;
        }
        (self.profile == crate::AccessProfile::Standard && !step_free)
            || (link.step_free()
                && self.permitted_node(link.from, step_free)
                && self.permitted_node(link.to, step_free))
    }

    fn permitted_node(&self, node: u32, step_free: bool) -> bool {
        let flags = self.access[node as usize];
        let code = flags & 3;
        let profile = if self.profile == crate::AccessProfile::Standard && step_free {
            crate::AccessProfile::StepFree
        } else {
            self.profile
        };
        (flags & GENERIC != 0 && code == 0) || profile.permits(code)
    }
}

impl TransitLayer {
    /// Return all declared entrances at the input point in stable stop order.
    /// An explicit pathway cannot end at a station container or a platform
    /// with stop_access=1. Of its possible endpoints only location_type=2
    /// is outdoors. Inferred links alone do not establish that fact.
    pub(crate) fn entrances_at(&self, point: (f64, f64)) -> &[u32] {
        if self.paths.links.is_empty() || !point.0.is_finite() || !point.1.is_finite() {
            return &[];
        }
        let location = |s: u32| (self.stop_lat[s as usize], self.stop_lon[s as usize]);
        let index = self.paths.entrances.get_or_init(|| {
            let mut seen = std::collections::BTreeSet::new();
            for link in &self.paths.links {
                if link.mode == 0 {
                    continue;
                }
                for s in [link.from, link.to] {
                    if self.paths.access[s as usize] & (MAPPED | INDOOR) == MAPPED
                        && location(s).0.is_finite()
                        && location(s).1.is_finite()
                    {
                        seen.insert(s);
                    }
                }
            }
            let mut ids: Vec<_> = seen.into_iter().collect();
            ids.sort_unstable_by(|&a, &b| {
                location(a)
                    .partial_cmp(&location(b))
                    .expect("finite stop coordinates")
                    .then(a.cmp(&b))
            });
            ids.into_boxed_slice()
        });
        let start = index.partition_point(|&s| location(s) < point);
        let end = index[start..].partition_point(|&s| location(s) == point);
        &index[start..start + end]
    }

    pub(crate) fn permits_call(&self, stop: u32) -> bool {
        self.paths
            .profile
            .permits(self.paths.access.get(stop as usize).copied().unwrap_or(0) & 3)
    }

    pub(crate) fn has_station_edges(&self) -> bool {
        !self.paths.links.is_empty()
    }

    /// Paths excluded because neither length, endpoints, a duration nor
    /// any supported mode-specific time model was available.
    pub fn n_unpriced_paths(&self) -> usize {
        self.paths
            .links
            .iter()
            .filter(|p| !self.paths.cost_known(p))
            .count()
    }

    /// Indoor anchors are usable for indexing but have no published point.
    pub(crate) fn has_stop_position(&self, index: usize) -> bool {
        self.paths
            .access
            .get(index)
            .is_none_or(|v| v & UNPLACED == 0)
    }

    /// Number of GTFS pathways in the source feeds, counting a two-way link once.
    pub fn n_pathways(&self) -> usize {
        self.paths.links.iter().filter(|l| l.mode != 0).count()
    }
    /// Inferred connectors. These are always reported separately.
    pub fn n_station_connectors(&self) -> usize {
        self.paths.links.len() - self.n_pathways()
    }
    /// Effective wheelchair boarding declaration after station inheritance.
    pub fn wheelchair_boarding(&self, stop: usize) -> Option<bool> {
        match self.paths.access.get(stop).copied().unwrap_or_default() & 3 {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
    /// True if this stop belongs to a station with GTFS pathways.
    pub fn mapped_station(&self, stop: usize) -> bool {
        self.paths.access.get(stop).is_some_and(|v| v & MAPPED != 0)
    }
}
