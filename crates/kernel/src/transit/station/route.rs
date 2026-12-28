//! Retained-label station search adapted from station_access.rs.
//! Modified for Viafold. Apache-2.0. Original attribution in licenses/journeys/NOTICE.
//! Viafold evaluates only the requested pair using a min-heap. Retain
//! slower short paths only when the passenger specified a distance budget.
use super::{Rate, TransitLayer, AREA_PARENT};
use crate::RouteError;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Constraints on declared station paths. Width and slope checks apply to
/// published measurements. Unknown accessibility remains unknown.
#[derive(Clone, Copy, Debug)]
pub struct StationOptions {
    /// Walking speed in km/h, used only where no traversal time was published.
    pub walk_kmh: f64,
    /// Time model for GTFS station pathways.
    pub pathway_timing: crate::PathwayTiming,
    /// Avoid stairs, escalators and known inaccessible stations or entrances.
    pub step_free: bool,
    /// Largest accepted absolute slope as a ratio.
    pub max_slope: Option<f64>,
    /// Minimum clear width in metres.
    pub min_width_m: Option<f64>,
    /// Optional distance bound in millimetres, inclusive.
    pub max_distance_mm: Option<u64>,
}

impl Default for StationOptions {
    fn default() -> Self {
        Self {
            walk_kmh: 3.6,
            pathway_timing: Default::default(),
            step_free: false,
            max_slope: None,
            min_width_m: None,
            max_distance_mm: None,
        }
    }
}

/// One directed edge, including the correct sign for this direction.
#[derive(Debug)]
pub struct StationStep<'a> {
    /// Original GTFS pathway_id or None for an inferred connector.
    pub pathway: Option<&'a str>,
    /// GTFS pathway_mode or zero for an inferred connector.
    pub mode: u8,
    /// Scoped origin key.
    pub from: &'a str,
    /// Scoped destination key.
    pub to: &'a str,
    /// Sign to follow, empty if absent.
    pub sign: &'a str,
    /// Walking or fixed traversal time in seconds.
    pub seconds: u32,
    /// Edge cost before rounding the walk, only for fractional models.
    pub duration_ms: Option<u64>,
    /// Known horizontal millimetres, zero when unavailable. Test
    /// `distance_known` before using this as an observation.
    pub distance_mm: u32,
    /// Length was published or derived from two known coordinates.
    pub distance_known: bool,
    /// Coordinates were supplied for both endpoints.
    pub positioned: bool,
    /// Source of the traversal model.
    pub time_source: &'static str,
    /// Slope present in the input.
    pub slope_known: bool,
    /// The duration came from traversal_time.
    pub timed: bool,
    /// Length was published rather than inferred from coordinates.
    pub measured: bool,
    /// Signed rise divided by run in the chosen direction.
    pub slope: f64,
    /// Published clear width, when present.
    pub width_m: Option<f64>,
    /// Positive ascending, negative descending, absent if omitted.
    pub stairs: Option<i32>,
}

/// Fastest feasible station path, with distance breaking ties.
#[derive(Debug)]
pub struct StationPath<'a> {
    /// Seconds on paths and connectors.
    pub seconds: u64,
    /// Sum of known horizontal millimetres. Check the individual steps
    /// before treating it as the complete distance.
    pub distance_mm: u64,
    /// Ordered directed steps.
    pub steps: Vec<StationStep<'a>>,
}

struct Label {
    millis: u64,
    distance: u64,
    parent: Option<(usize, u32)>,
    active: bool,
}

fn invalid(message: &str) -> RouteError {
    RouteError::Invalid(message.to_owned())
}

impl TransitLayer {
    /// Route from one unscoped stop_id to another in the named feed. Return
    /// None when no allowed directed path exists. Unknown identifiers fail.
    /// No street walk is invented for an absent station path.
    pub fn station_path(
        &self,
        feed: &str,
        from: &str,
        to: &str,
        options: StationOptions,
    ) -> Result<Option<StationPath<'_>>, RouteError> {
        if !(0.1..=12.0).contains(&options.walk_kmh)
            || options.max_slope.is_some_and(|s| !s.is_finite() || s < 0.)
            || options
                .min_width_m
                .is_some_and(|s| !s.is_finite() || s <= 0.)
        {
            return Err(invalid("invalid station path constraints"));
        }
        let find = |id: &str| {
            self.stop_ids
                .iter()
                .position(|key| key.split_once(':') == Some((feed, id)))
                .map(|s| s as u32)
                .ok_or_else(|| invalid("unknown station node"))
        };
        let start = find(from)?;
        let end = find(to)?;
        if !self.paths.permitted_node(start, options.step_free)
            || !self.paths.permitted_node(end, options.step_free)
        {
            return Ok(None);
        }
        let rate = Rate::new(options.walk_kmh, options.pathway_timing);
        let mut labels = vec![Label {
            millis: 0,
            distance: 0,
            parent: None,
            active: true,
        }];
        let mut retained = HashMap::from([(start, vec![0usize])]);
        let mut heap = BinaryHeap::from([Reverse((0u64, 0u64, start, 0usize))]);
        while let Some(Reverse((time, dist, at, i))) = heap.pop() {
            if !labels[i].active {
                continue;
            }
            if at == end {
                let mut steps = Vec::new();
                let mut cursor = i;
                while let Some((parent, key)) = labels[cursor].parent {
                    let charged =
                        labels[cursor].millis.div_ceil(1000) - labels[parent].millis.div_ceil(1000);
                    steps.push(
                        self.station_step(key, charged as u32, rate)
                            .ok_or_else(|| invalid("invalid station step"))?,
                    );
                    cursor = parent;
                }
                steps.reverse();
                return Ok(Some(StationPath {
                    seconds: time.div_ceil(1000),
                    distance_mm: dist,
                    steps,
                }));
            }
            if at != start && self.paths.access[at as usize] & AREA_PARENT != 0 {
                continue;
            }
            let Some(edges) = self.paths.out.get(&at) else {
                continue;
            };
            for &key in edges {
                let link = &self.paths.links[(key / 2) as usize];
                if !self.paths.active(link, options.step_free)
                    || (options.max_distance_mm.is_some() && !self.paths.distance_known(link))
                    || options.max_slope.is_some_and(|s| s < link.slope.abs())
                    || options
                        .min_width_m
                        .is_some_and(|w| link.width > 0. && w > link.width)
                {
                    continue;
                }
                let next = if key & 1 == 0 { link.to } else { link.from };
                let distance = dist + link.length_mm() as u64;
                if options.max_distance_mm.is_some_and(|d| distance > d) {
                    continue;
                }
                let millis = time + self.step_cost(key, link, rate).0;
                let frontier = retained.entry(next).or_insert_with(Vec::new);
                let dominates = |a, b, c, d| {
                    if options.max_distance_mm.is_some() {
                        a <= c && b <= d
                    } else {
                        (a, b) <= (c, d)
                    }
                };
                if frontier
                    .iter()
                    .any(|&j| dominates(labels[j].millis, labels[j].distance, millis, distance))
                {
                    continue;
                }
                frontier.retain(|&j| {
                    let old = &mut labels[j];
                    old.active = !dominates(millis, distance, old.millis, old.distance);
                    old.active
                });
                if labels.len() >= 250_000 {
                    return Err(invalid("station path search limit reached"));
                }
                let id = labels.len();
                labels.push(Label {
                    millis,
                    distance,
                    parent: Some((i, key)),
                    active: true,
                });
                frontier.push(id);
                heap.push(Reverse((millis, distance, next, id)));
            }
        }
        Ok(None)
    }
}

impl TransitLayer {
    fn step_cost(&self, key: u32, p: &super::Link, rate: Rate) -> (u64, &'static str) {
        if rate.fractional() {
            if let Some(charge) = self.clock(p).charge(rate, key & 1 != 0) {
                return charge;
            }
        }
        let source = if p.timed {
            "traversal_time"
        } else if p.mode == 2 && p.seconds > 0 {
            "stair_count"
        } else if p.length_mm() == 0 {
            "minimum"
        } else if p.measured {
            "length"
        } else {
            "coordinates"
        };
        (u64::from(p.duration(rate.mms)) * 1000, source)
    }

    pub(crate) fn station_step(
        &self,
        key: u32,
        seconds: u32,
        rate: Rate,
    ) -> Option<StationStep<'_>> {
        let p = self.paths.links.get((key / 2) as usize)?;
        if (key & 1 != 0 && !p.both) || !self.paths.active(p, false) {
            return None;
        }
        let reverse = key & 1 != 0;
        let (a, b, sign) = if reverse {
            (p.to, p.from, -1)
        } else {
            (p.from, p.to, 1)
        };
        let (ms, time_source) = self.step_cost(key, p, rate);
        Some(StationStep {
            pathway: (p.mode != 0).then_some(p.id.as_str()),
            mode: p.mode,
            from: &self.stop_ids[a as usize],
            to: &self.stop_ids[b as usize],
            sign: &p.signs[usize::from(reverse)],
            seconds,
            distance_mm: p.length_mm() as u32,
            timed: p.timed,
            positioned: self.paths.positioned(p),
            distance_known: self.paths.distance_known(p),
            slope_known: p.slope_known,
            time_source,
            duration_ms: rate.fractional().then_some(ms),
            measured: p.measured,
            slope: p.slope * f64::from(sign),
            width_m: (p.width > 0.).then_some(p.width),
            stairs: (p.steps != 0).then_some(p.steps * sign),
        })
    }
}
