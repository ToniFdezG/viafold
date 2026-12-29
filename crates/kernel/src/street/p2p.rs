// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! R5's `StreetRouter` with its states kept, for the street legs of
//! `detailed_itineraries()`.
//!
//! The travel-time searches of [`super::router`] keep one time per edge and
//! may pop equal times in any order, which gives the right times but not
//! R5's paths: which of two equally fast paths R5 reports depends on the
//! order in which `java.util.PriorityQueue` hands out equal keys, on the A*
//! heuristic toward a destination, on target pruning, and on the order of
//! the states R5 keeps per edge. From `StreetRouter.route()` (R5 7.6)
//! this module retains a state arena with back pointers, per-edge
//! lists of `bestStatesAtEdge` in insertion order, the queue rules,
//! the `StopVisitor` of transit stop searches (minimum five minutes
//! by bicycle or car), reverse searches (for
//! egress legs), and `getState(Split)` / `getStateAtVertex` with their
//! tie rules. Direct walking and bicycle searches use a [contracted
//! plane](plane) for safe pruning and can keep separate [vertex
//! arrivals](direct) when the next turn has no cost. Tied geometry can
//! differ from an edge search. The elapsed time must agree.
//!
//! Every stop inside the travel budget remains eligible. The first
//! 200 stops may all be closed, have the wrong modes or serve a
//! different part of town. A car search toward a destination (the
//! direct car trip of the itineraries and of `trip_options()`) returns the
//! fastest route. R5 estimates the time left at 2.22 m/s, far below the
//! speed of most streets, so its search is not exact and returns slower,
//! often longer routes than its own travel-time matrix times. Here the
//! estimate never overstates the time left ([`CarBound`],
//! [`Router::car_estimate`]), the search stops when no state left can
//! arrive sooner, and two states inside the same turn restrictions are
//! compared by time.
//!
//! Another: when the origin and the destination meet the same street
//! segment, R5's search reaches the destination only from an end of the
//! segment (to a corner and back); [`Router::along_segment`] gives the trip
//! straight along the segment, which the direct trip of the itineraries
//! takes when it is faster, as the travel-time matrices do.
//!
//! A third: a bicycle travels the parts of the street segments at the
//! start and the end of a trip as those segments allow, as the travel-time
//! matrices time them ([`bicycle_end_mode`]: ridden where a cyclist may
//! ride the direction travelled at `max_lts`, walked where not); R5 rides
//! the parts at the origin, and times the part at the destination by the
//! mode of the state arriving at its vertex.

mod area;
pub(crate) use area::WalkArea;
mod direct;
mod foot;
mod timed;

fn end_seconds(distance_mm: i32, factor: f64, speed: f32) -> i32 {
    (f64::from(distance_mm) * factor / 1000.0 / f64::from(speed) + 0.5).floor() as i32
}
mod labels;
mod plane;
pub(crate) use plane::Plane;
mod trace;
use super::flags::*;
use super::labels::cms_to_ms;
use super::link::Split;
use super::router::{bicycle_end_mode, bicycle_mode_on, car_turn_cost, Mode};
use super::stops::StopIndex;
use super::StreetNetwork;
use labels::{Comparison, Labels};
use std::collections::{HashMap, HashSet};
pub(crate) use trace::Trace;

/// The hash of the edge keys of [`Router::at_edge`] (rustc's `FxHasher`
/// on one word): much faster than SipHash, and nothing depends on the
/// order of that map, which is never iterated.
#[derive(Default)]
struct EdgeHash(u64);

impl std::hash::Hasher for EdgeHash {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type EdgeMap<V> = HashMap<u32, V, std::hash::BuildHasherDefault<EdgeHash>>;

/// No state (`backState == null`).
pub(crate) const NONE: u32 = u32::MAX;

/// What the estimate of a car search toward a destination needs, derived
/// once per network ([`StreetNetwork::car_bound`]; a street scenario makes a
/// new network, with its own).
///
/// A car search toward a destination estimates the time left from a vertex
/// as the straight-line distance to the destination's split point at the
/// speed of the fastest car edge of the network, so that it never
/// overstates it and the search returns the fastest route (an A* search
/// with an admissible estimate). The straight line is measured on a plane
/// that shortens every length the network measures:
///
/// - the metres of a degree of latitude are the least of the network's
///   measures (the 111,111.111 m of a split's partial edges; the
///   haversine of the edge lengths gives 111,132.9 m), less 0.1%;
/// - a degree of longitude is that times the cosine of the largest
///   latitude (in absolute value) of any vertex or point of the edges'
///   geometry, widened by 0.05 degrees (about 5.5 km, more than any link
///   to a point and than the bulge of a great circle over an edge), less
///   0.1%. Over any curve inside that band of latitudes the plane's length
///   is the shorter, and the length of a path is at least its straight
///   line on the plane (triangle inequality).
///
/// See [`Router::car_estimate`] for the margins of the rounding of times.
///
/// The straight line alone is a weak bound where most streets are much
/// slower than the fastest one, so the estimate is the larger of it and
/// the landmark bound of [`super::landmarks`], also never above the time
/// left.
#[derive(Debug, Clone)]
pub(crate) struct CarBound {
    /// Millimetres per second: the largest car speed of an edge open to
    /// cars, as the searches read it (`cms_to_ms`, an `f32`); 0 when no
    /// edge is open to cars.
    pub(crate) speed_mm_s: f64,
    /// Millimetres on the plane per fixed-point unit (1e-7 degrees) of
    /// latitude and of longitude.
    mm_per_lat: f64,
    mm_per_lon: f64,
    landmarks: super::landmarks::Landmarks,
}

impl CarBound {
    pub(crate) fn of(net: &StreetNetwork) -> CarBound {
        let mut speed = 0.0f64;
        for (e, &f) in net.edge_flags.iter().enumerate() {
            if f & ALLOWS_CAR != 0 {
                let s = f64::from(cms_to_ms(net.edge_speed_cms[e]));
                if s > speed {
                    speed = s;
                }
            }
        }
        let max_abs_lat = net
            .v_lat
            .iter()
            .copied()
            .chain(net.geom.iter().map(|(lat, _)| lat))
            .map(|l| i64::from(l).abs())
            .max()
            .unwrap_or(0);
        let band = (max_abs_lat as f64 / 1e7 + 0.05).min(90.0);
        // 111,111.111 m a degree, in millimetres per 1e-7 degrees
        let mm_per_lat = 111_111.111 * 1000.0 / 1e7 * (1.0 - 1e-3);
        let mm_per_lon = mm_per_lat * band.to_radians().cos().max(0.0) * (1.0 - 1e-3);
        CarBound {
            speed_mm_s: speed * 1000.0,
            mm_per_lat,
            mm_per_lon,
            landmarks: super::landmarks::Landmarks::of(net),
        }
    }
}

/// Keep the queue and schedule in seconds while carrying the fraction
/// already rounded up. Millisecond accumulation avoids adding nearly
/// one second for every short edge. Whole-second policies use zero credit.
pub(crate) fn walk_ms(mm: i32, speed: f32) -> i64 {
    (f64::from(mm.max(0)) / f64::from(speed)).ceil() as i64
}

// Starts and reverse egress use the same off-street speed. The stair
// factor applies before rounding and never changes the connector.
fn partial_walk_ms(on: i32, off: i32, speed: f32, factor: f64) -> i64 {
    ((f64::from(on) * factor + f64::from(off)) / f64::from(speed)).ceil() as i64
}

fn ceiling(ms: i64) -> (i32, u16) {
    let ms = ms.clamp(0, i64::from(i32::MAX) * 1000);
    let secs = (ms + 999) / 1000;
    (secs as i32, (1000 * secs - ms) as u16)
}

impl St {
    pub(crate) fn millis(&self) -> i64 {
        i64::from(self.dur) * 1000 - i64::from(self.credit)
    }
}

/// One `StreetRouter.State`.
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq, Eq))]
pub(crate) struct St {
    credit: u16,
    pub(crate) vertex: u32,
    /// `backEdge`; negative for a state not made by traversing an edge.
    pub(crate) back_edge: i32,
    pub(crate) dur: i32,
    /// Millimetres.
    pub(crate) dist: i32,
    /// `streetMode`: the mode the last edge was traversed by (a bicycle
    /// search walks some edges).
    pub(crate) mode: Mode,
    pub(crate) back: u32,
    /// Index into the restriction maps, or `NONE` (`turnRestrictions == null`).
    tr: u32,
}

/// Restriction progress, `(restriction, position)` sorted by restriction
/// (R5's `TIntIntMap turnRestrictions`; its iteration order changes no
/// outcome).
type RMap = Vec<(u32, u32)>;

/// `java.util.PriorityQueue` with a comparator on an `int` key: the same
/// sift rules, so equal keys leave in R5's order.
#[derive(Default)]
struct JavaQueue {
    a: Vec<(i32, u32)>,
}

impl JavaQueue {
    fn is_empty(&self) -> bool {
        self.a.is_empty()
    }

    fn offer(&mut self, x: (i32, u32)) {
        let mut k = self.a.len();
        self.a.push(x);
        while k > 0 {
            let parent = (k - 1) >> 1;
            let e = self.a[parent];
            if x.0 >= e.0 {
                break;
            }
            self.a[k] = e;
            k = parent;
        }
        self.a[k] = x;
    }

    fn poll(&mut self) -> Option<(i32, u32)> {
        let last = self.a.pop()?;
        if self.a.is_empty() {
            return Some(last);
        }
        let result = self.a[0];
        let n = self.a.len();
        let half = n >> 1;
        let mut k = 0;
        while k < half {
            let mut child = 2 * k + 1;
            let mut c = self.a[child];
            let right = child + 1;
            if right < n && c.0 > self.a[right].0 {
                child = right;
                c = self.a[child];
            }
            if last.0 <= c.0 {
                break;
            }
            self.a[k] = c;
            k = child;
        }
        self.a[k] = last;
        Some(result)
    }
}

/// Request settings a search reads (R5 `ProfileRequest`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Req {
    /// `walkSpeed`, `bikeSpeed` in m/s as `float`.
    pub(crate) walk: f32,
    pub(crate) bike: f32,
    /// `bikeTrafficStress` (`max_lts`).
    pub(crate) lts: i32,
    pub(crate) walk_intersections: bool,
    pub(crate) stairs_time_factor: f64,
    pub(crate) rate: crate::transit::station::Rate,
}

impl Req {
    pub(crate) fn meters_per_second(kmh: f64) -> f32 {
        (kmh * 5.0 / 18.0) as f32
    }

    pub(crate) fn new(walk_speed: f64, bike_speed: f64, max_lts: i32) -> Self {
        Req {
            walk: Self::meters_per_second(walk_speed),
            bike: Self::meters_per_second(bike_speed),
            lts: max_lts,
            walk_intersections: false,
            stairs_time_factor: 1.0,
            rate: crate::transit::station::Rate::new(walk_speed, Default::default()),
        }
    }

    /// `getSpeedForMode` (car: R5's unused `carSpeed` default).
    fn speed(&self, mode: Mode) -> f32 {
        match mode {
            Mode::Walk => self.walk,
            Mode::Bicycle => self.bike,
            Mode::Car => 2.22f32,
        }
    }
}

/// What [`Router::car_estimate`] reads for one destination.
struct CarEst<'a> {
    /// `None`: no estimate (a plain search; tests compare with it).
    bound: Option<&'a CarBound>,
    /// Millimetres of margin for the destination's partial edge.
    margin_mm: f64,
    /// The landmark rows of the destination edge's two vertices, and the
    /// seconds the search adds from each to the destination's split.
    ends: [(&'a [u16], i32); 2],
}

/// The trip of [`Router::along_segment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AlongSegment {
    /// The directed edge travelled along.
    pub(crate) edge: u32,
    /// The mode it is travelled by (a bicycle may be walked).
    pub(crate) mode: Mode,
    /// Seconds from the origin: its walk off the street and the length
    /// along the segment.
    pub(crate) dur: i32,
}

/// A street search, as one `StreetRouter` instance.
pub(crate) struct Router<'a> {
    pub(crate) net: &'a StreetNetwork,
    pub(crate) mode: Mode,
    pub(crate) reverse: bool,
    pub(crate) req: Req,
    /// `timeLimitSeconds` (0: none).
    pub(crate) time_limit: i32,
    /// `distanceLimitMeters` (0: none).
    pub(crate) distance_limit_m: i32,
    /// Transit stop search with the reverse index and the
    /// `StopVisitor`'s minimum time.
    stop_search: Option<(&'a StopIndex, i32)>,
    /// Only for an endpoint tree seeded at GTFS entrances without a street split.
    station_walk: bool,
    /// `StopVisitor.stops`: stop -> seconds.
    pub(crate) stops: HashMap<u32, i32>,
    /// The stops of `stops` in the order they were first put (the order
    /// of R5's `TIntIntHashMap` follows from it).
    pub(crate) stops_order: Vec<u32>,
    pub(crate) states: Vec<St>,
    maps: Vec<RMap>,
    /// `bestStatesAtEdge`: per edge, its live states in insertion order.
    at_edge: Labels,
    walk_tree: Option<foot::Tree>,
    timed: Option<timed::Timed>,
    replay: Option<std::sync::Arc<Trace>>,
    queue: JavaQueue,
    dest: Option<Split>,
    /// A time-ordered transfer search can stop at the first arrival here.
    pub(crate) target_vertex: Option<u32>,
    best_at_dest: i32,
    pub(crate) origin_split: Option<Split>,
    /// A car search toward a destination (set by `route()`): see
    /// [`Router::car_estimate`].
    car: Option<CarEst<'a>>,
    surface: Option<plane::Bound<'a>>,
    /// Restrictions by their last edge, for reverse searches (indices into
    /// `reverse_restrictions`).
    reverse_starts: Vec<(u32, u32)>,
    /// Set when the search met something R5 does not reproduce (see
    /// [`Router::unsupported`]).
    pub(crate) unsupported: Option<&'static str>,
    /// The via edges of a turn restriction with two or more of them may
    /// be in either order: R5 reverses that array in place, in the network
    /// every search shares, on each check of a reverse car search
    /// (`TurnRestriction.reverse` in `canTurnFrom`), so the order a check
    /// sees depends on every earlier check, in this call or an earlier one,
    /// on any thread. The arrays reversed are those of the `no_`
    /// restrictions (forward and reverse searches share them) and of the
    /// `no_` ones R5 derives from `only_` restrictions for reverse searches;
    /// no search reverses the array of a forward `only_` restriction. A
    /// check whose outcome depends on the order is "ambiguous".
    ///
    /// With `via_fresh`, the orders are those of a network on which no
    /// reverse car search ran before the pair, each array reversed by every
    /// check of the pair's own reverse searches, in the order they run:
    /// `via_fresh` holds, per array ([`Router::via_key`]), whether it is
    /// reversed now. With `via_choices`, the `i`-th ambiguous check met
    /// takes the order `choices[i]` (`true`: reversed), or, past the end,
    /// reversed in a reverse search and as built in a forward one. Both
    /// record the orders their ambiguous checks took in `via_used`. With
    /// neither, the order is the one built, and a reverse search that
    /// checks such a restriction sets `unsupported`.
    pub(crate) via_choices: Option<Vec<bool>>,
    pub(crate) via_fresh: Option<HashMap<u64, bool>>,
    pub(crate) via_used: Vec<bool>,
    /// Relations of the network's `no_` restrictions with two or more via
    /// edges, found on the first reverse check that needs them.
    shared_via: Option<HashSet<i64>>,
}

impl<'a> Router<'a> {
    // A coordinate and a projected split round independently to 1e-7
    // degrees. Edge lengths also round independently to millimetres.
    // An endpoint within one coordinate unit carries no turn bearing.
    fn at_vertex(&self, split: &Split, v: u32) -> bool {
        self.net.v_lat[v as usize].abs_diff(split.fixed_lat) <= 1
            && self.net.v_lon[v as usize].abs_diff(split.fixed_lon) <= 1
    }

    /// Planar projection and stored edge lengths round independently.
    /// For millisecond walks at the actual end, use the whole edge from
    /// the first vertex and zero from the last. Keep the original split
    /// for cache identity and for the sampled street clock.
    pub(crate) fn cost_split(&self, mut split: Split) -> Split {
        if self.mode != Mode::Walk
            || !self.req.walk_intersections
            || split.distance1_mm == 0
            || split.vertex0 == split.vertex1
        {
            return split;
        }
        let net = self.net;
        let end = split.vertex1 as usize;
        let point = (split.fixed_lat, split.fixed_lon);
        if point == (net.v_lat[end], net.v_lon[end]) {
            // A shape can visit the end coordinates earlier in the way.
            // Only coincident trailing points leave no distance to walk.
            let k = split.edge as usize / 2;
            let (a, b) = net.pair_geom.get(k);
            if net
                .geom
                .range((a + split.seg) as usize, b as usize)
                .all(|p| p == point)
            {
                split.distance0_mm = net.pair_length_mm[k];
                split.distance1_mm = 0;
            }
        }
        split
    }

    /// A signal and the absolute change in bearing affect the path that
    /// wins. Synthetic stop links have no real bearing. At an endpoint
    /// snapped exactly to a vertex there is no incoming street to turn from.
    fn foot_turn_ms(&self, before: &St, edge: usize) -> i64 {
        if before.back_edge < 0
            || (before.back == NONE
                && self
                    .origin_split
                    .as_ref()
                    .is_some_and(|s| self.at_vertex(s, before.vertex)))
        {
            return 0;
        }
        let previous = before.back_edge as usize;
        let net = self.net;
        if (net.edge_flags[edge] | net.edge_flags[previous]) & (LINK | PATHWAY) != 0 {
            return 0;
        }
        let (from, to) = if self.reverse {
            (edge, previous)
        } else {
            (previous, edge)
        };
        let delta = (net.in_angle(to) - net.out_angle(from) + 180).rem_euclid(360) - 180;
        let turn = (50.0 * f64::from(delta.abs()) / f64::from(self.req.walk)).ceil() as i64;
        let signal = net.v_flags[before.vertex as usize] & super::vertex_flags::WALK_SIGNAL != 0;
        turn + if signal { 15_000 } else { 0 }
    }

    pub(crate) fn new(net: &'a StreetNetwork, mode: Mode, req: Req, reverse: bool) -> Self {
        let mut reverse_starts = Vec::new();
        if reverse && mode == Mode::Car {
            reverse_starts = net
                .reverse_restrictions
                .iter()
                .enumerate()
                .map(|(i, r)| (r.to_edge, i as u32))
                .collect();
            reverse_starts.sort_unstable();
        }
        Router {
            net,
            mode,
            reverse,
            req,
            time_limit: 0,
            distance_limit_m: 0,
            stop_search: None,
            station_walk: false,
            stops: HashMap::new(),
            stops_order: Vec::new(),
            states: Vec::new(),
            maps: Vec::new(),
            at_edge: Labels::default(),
            walk_tree: None,
            timed: None,
            replay: None,
            queue: JavaQueue::default(),
            dest: None,
            target_vertex: None,
            best_at_dest: i32::MAX,
            origin_split: None,
            car: None,
            surface: None,
            reverse_starts,
            unsupported: None,
            via_choices: None,
            via_fresh: None,
            via_used: Vec::new(),
            shared_via: None,
        }
    }

    /// Make this a transit stop search (`transitStopSearch = true`):
    /// The stop index omits street vertices and unserved indoor nodes.
    pub(crate) fn stop_search(&mut self, vertex_stop: &'a StopIndex) {
        // ProfileRequest.getMinTimeSeconds: minBikeTime, minCarTime = 5
        let min = match self.mode {
            Mode::Walk => 0,
            Mode::Bicycle | Mode::Car => 300,
        };
        self.stop_search = Some((vertex_stop, min));
    }

    pub(crate) fn set_destination(&mut self, split: Split) {
        self.dest = Some(split);
    }

    /// The mode the search's mode travels the part of directed edge `e`
    /// at the start or the end of a trip by: a bicycle by
    /// [`bicycle_end_mode`], any other mode by itself.
    fn end_mode(&self, e: usize) -> Mode {
        match self.mode {
            Mode::Bicycle => bicycle_end_mode(self.net.edge_flags[e], self.req.lts),
            m => m,
        }
    }

    // Only the distance traveled on a tagged flight is weighted. Keep
    // physical distance for budgets, draw geometry and straight connectors.
    #[inline]
    fn stair_factor(&self, edge: usize) -> f64 {
        if self.req.stairs_time_factor != 1.0
            && self.mode == Mode::Walk
            && self.net.pair_class[edge / 2] == super::STEPS
        {
            self.req.stairs_time_factor
        } else {
            1.0
        }
    }

    fn speed_on(&self, e: usize, mode: Mode) -> f32 {
        match mode {
            Mode::Car => cms_to_ms(self.net.edge_speed_cms[e]),
            m => self.req.speed(m),
        }
    }

    fn push_state(&mut self, s: St) -> u32 {
        self.states.push(s);
        (self.states.len() - 1) as u32
    }

    fn put_at_edge(&mut self, e: u32, id: u32) {
        let added = self.at_edge.offer(e, id, |_| Comparison::Incomparable);
        debug_assert!(added);
    }

    /// Keep a potential on the queue only. Stored states and cached
    /// paths need just the travelled time and predecessor.
    fn offer(&mut self, id: u32) {
        let s = &self.states[id as usize];
        let estimate = match (&self.car, self.dest) {
            (Some(car), Some(d)) => self.car_estimate(car, &d, s.vertex as usize),
            _ => self
                .surface
                .as_ref()
                .map_or(0, |p| p.seconds(self.net, s.vertex)),
        };
        self.queue.offer((s.dur.saturating_add(estimate), id));
    }

    // A one-way footway is accessible at a landing. There is no
    // partial street to traverse, even when the adjacent edge points
    // against the search. Use its ID only to record the actual vertex
    // and orient the geometry. Full edges retain their own permissions.
    fn start_landing(&mut self, split: &Split, edge: u32) {
        debug_assert_eq!(self.mode, Mode::Walk);
        let incoming = if self.reverse { edge } else { edge ^ 1 };
        let off = split.distance_to_edge_mm;
        let (dur, credit) = if self.req.walk_intersections {
            ceiling(walk_ms(off, self.req.walk))
        } else {
            (off / ((self.req.walk * 1000.) as i32), 0)
        };
        if self.reverse && self.time_limit > 0 && dur >= self.time_limit {
            return;
        }
        let id = self.push_state(St {
            vertex: split.vertex0,
            back_edge: incoming as i32,
            dur,
            dist: off,
            credit,
            mode: Mode::Walk,
            back: NONE,
            tr: NONE,
        });
        self.offer(id);
        self.put_at_edge(incoming, id);
    }

    /// `setOrigin(lat, lon)` once the split is found: the two start states,
    /// queued and recorded, without the limit check.
    ///
    /// A bicycle travels each part of the split edge as the travel-time
    /// matrices time it ([`bicycle_end_mode`]): ridden where it may ride
    /// that direction, walked where it may not (the start state's mode is
    /// then `Walk`). R5 rides both parts.
    pub(crate) fn set_origin_split(&mut self, split: Split) {
        self.origin_split = Some(split);
        if let Some(edge) = split.landing(self.net) {
            self.start_landing(&split, edge);
            return;
        }
        let split = self.cost_split(split);
        let fwd = split.edge as usize;
        let off = split.distance_to_edge_mm / ((self.req.walk * 1000.0f32) as i32);
        let m1 = self.end_mode(fwd);
        let m0 = self.end_mode(fwd + 1);
        let sp1 = self.speed_on(fwd, m1);
        let d1 = ((split.distance1_mm / 1000) as f32 / sp1) as i32 + off;
        let sp0 = self.speed_on(fwd + 1, m0);
        let d0 = ((split.distance0_mm / 1000) as f32 / sp0) as i32 + off;
        let (mut v0, mut v1) = (split.vertex0, split.vertex1);
        if self.reverse {
            std::mem::swap(&mut v0, &mut v1);
        }
        let mk = |vertex, edge: usize, dur, dist| St {
            credit: 0,
            vertex,
            back_edge: edge as i32,
            dur,
            dist,
            mode: self.mode,
            back: NONE,
            tr: NONE,
        };
        let mut s0 = mk(
            v0,
            fwd + 1,
            d0,
            split.distance0_mm + split.distance_to_edge_mm,
        );
        let mut s1 = mk(v1, fwd, d1, split.distance1_mm + split.distance_to_edge_mm);
        let factor = self.stair_factor(fwd);
        if self.mode == Mode::Walk && (self.req.walk_intersections || factor != 1.) {
            for (state, on) in [(&mut s0, split.distance0_mm), (&mut s1, split.distance1_mm)] {
                if self.req.walk_intersections {
                    (state.dur, state.credit) = ceiling(partial_walk_ms(
                        on,
                        split.distance_to_edge_mm,
                        self.req.walk,
                        factor,
                    ));
                } else {
                    let seconds = (on / 1000) as f32 / self.req.walk;
                    state.dur = off.saturating_add((f64::from(seconds) * factor) as i32);
                }
            }
        }
        s0.mode = m0;
        s1.mode = m1;
        self.start_turn_restriction(self.mode, &mut s0);
        self.start_turn_restriction(self.mode, &mut s1);
        let a = self.push_state(s0);
        let b = self.push_state(s1);
        self.offer(a);
        self.offer(b);
        self.put_at_edge(fwd as u32 + 1, a);
        self.put_at_edge(fwd as u32, b);
    }

    /// `setOrigin(int fromVertex)`: one state with no back edge, queued but
    /// not recorded.
    pub(crate) fn set_origin_vertex(&mut self, v: u32) {
        let id = self.push_state(St {
            credit: 0,
            vertex: v,
            back_edge: -1,
            dur: 0,
            dist: 0,
            mode: self.mode,
            back: NONE,
            tr: NONE,
        });
        self.offer(id);
    }

    /// The origin of an egress search: a reverse search from a point,
    /// seeded with the partial edges to the split and the walk off the
    /// street, as the costs RAPTOR gets. False when no seed survives.
    pub(crate) fn set_egress_origin(&mut self, split: Split) -> bool {
        debug_assert!(self.reverse);
        self.origin_split = Some(split);
        if let Some(edge) = split.landing(self.net) {
            self.start_landing(&split, edge);
            return !self.queue.is_empty();
        }
        let split = self.cost_split(split);
        self.seed(
            split.vertex0,
            split.edge,
            split.distance0_mm,
            split.distance_to_edge_mm,
        );
        self.seed(
            split.vertex1,
            split.edge + 1,
            split.distance1_mm,
            split.distance_to_edge_mm,
        );
        !self.queue.is_empty()
    }

    fn seed(&mut self, vertex: u32, edge: u32, partial_mm: i32, off_mm: i32) {
        let e = edge as usize;
        let probe_start = St {
            credit: 0,
            vertex: self.net.edge_to(e) as u32,
            back_edge: -1,
            dur: 0,
            dist: 0,
            mode: self.mode,
            back: NONE,
            tr: NONE,
        };
        let mut probe = self.traverse_with(&probe_start, NONE, e, self.req.lts);
        if probe.is_none() && self.mode == Mode::Bicycle && self.req.lts > 0 && self.req.lts < 4 {
            probe = self.traverse_with(&probe_start, NONE, e, 4);
        }
        let Some(probe) = probe else { return };
        let len = self.net.pair_length_mm[e / 2];
        let factor = self.stair_factor(e);
        // The probe already includes the factor. Keep the same prorating
        // rule at unit cost and above, including the full-edge ceiling.
        let partial_s = if partial_mm == 0 {
            0
        } else {
            (f64::from(probe.dur) * (f64::from(partial_mm) / f64::from(len))) as i32
        };
        let off_s = off_mm / ((1000.0f32 * self.req.walk) as i32);
        let (dur, credit) = if self.req.walk_intersections && self.mode == Mode::Walk {
            ceiling(partial_walk_ms(partial_mm, off_mm, self.req.walk, factor))
        } else {
            (partial_s.saturating_add(off_s), 0)
        };
        if self.time_limit > 0 && dur >= self.time_limit {
            return;
        }
        let mut st = St {
            credit,
            vertex,
            back_edge: edge as i32,
            dur,
            dist: partial_mm + off_mm,
            mode: probe.mode,
            back: NONE,
            tr: NONE,
        };
        self.start_turn_restriction(probe.mode, &mut st);
        let id = self.push_state(st);
        self.offer(id);
        self.put_at_edge(edge, id);
    }

    /// `EdgeStore.startTurnRestriction(streetMode, reverseSearch, s1)`:
    /// `prev_mode` is the mode of the state left.
    fn start_turn_restriction(&mut self, prev_mode: Mode, s: &mut St) {
        if prev_mode != Mode::Car || s.back_edge < 0 {
            return;
        }
        let e = s.back_edge as u32;
        let starting: Vec<u32> = if self.reverse {
            let lo = self.reverse_starts.partition_point(|&(f, _)| f < e);
            self.reverse_starts[lo..]
                .iter()
                .take_while(|&&(f, _)| f == e)
                .map(|&(_, r)| r)
                .collect()
        } else {
            if self.net.edge_flags[e as usize] & RESTRICTION_START == 0 {
                return;
            }
            self.net.restrictions_starting_at(e).collect()
        };
        if starting.is_empty() {
            return;
        }
        let mut map = if s.tr == NONE {
            RMap::new()
        } else {
            self.maps[s.tr as usize].clone()
        };
        for r in starting {
            match map.binary_search_by_key(&r, |&(k, _)| k) {
                Ok(i) => map[i].1 = 1,
                Err(i) => map.insert(i, (r, 1)),
            }
        }
        self.maps.push(map);
        s.tr = (self.maps.len() - 1) as u32;
    }

    /// `canTurnFrom(s0, s1)` for a step onto `edge`: `None` when forbidden,
    /// else the restriction progress the new state carries (`None` inside
    /// for no map).
    fn can_turn_from(&mut self, s0: &St, edge: u32) -> Option<Option<RMap>> {
        if s0.tr == NONE || s0.mode != Mode::Car {
            return Some(None);
        }
        let mut out = RMap::new();
        for &(r, pos) in &self.maps[s0.tr as usize] {
            let rest = if self.reverse {
                &self.net.reverse_restrictions[r as usize]
            } else {
                &self.net.restrictions[r as usize]
            };
            let via = &rest.via_edges;
            let k = via.len();
            let to_edge = if self.reverse {
                rest.from_edge
            } else {
                rest.to_edge
            };
            let p = (pos - 1) as usize;
            // the order of the via edges R5 compares with: as built, or
            // reversed (see `via_fresh`)
            let mut reversed_now = false;
            if k > 1 {
                if let Some(key) = Self::via_key(self.net, &mut self.shared_via, self.reverse, r) {
                    // whether the step's outcome depends on the order
                    let ambiguous = p < k && {
                        let (built, reversed) = (via[p], via[k - 1 - p]);
                        built != reversed && ((edge == built) != (edge == reversed))
                    };
                    if let Some(fresh) = &mut self.via_fresh {
                        let state = fresh.entry(key).or_insert(false);
                        if self.reverse {
                            *state = !*state; // TurnRestriction.reverse
                        }
                        reversed_now = *state;
                        if ambiguous {
                            self.via_used.push(reversed_now);
                        }
                    } else if let Some(choices) = &self.via_choices {
                        if ambiguous {
                            let i = self.via_used.len();
                            reversed_now = choices.get(i).copied().unwrap_or(self.reverse);
                            self.via_used.push(reversed_now);
                        }
                    } else if self.reverse {
                        // the reversal changes the network for every later
                        // search: see `via_fresh`
                        self.unsupported = Some(
                            "a car search backwards through a turn restriction with two or more \
                             via ways",
                        );
                    }
                }
            }
            if p < k {
                let expected = if reversed_now { via[k - 1 - p] } else { via[p] };
                if edge != expected {
                    if rest.only {
                        return None;
                    }
                } else {
                    out.push((r, pos + 1));
                }
            } else if to_edge != edge {
                if rest.only {
                    return None;
                }
            } else if !rest.only {
                return None;
            }
        }
        Some(Some(out))
    }

    /// The via edge array R5 may have reversed that restriction `r` of a
    /// search (reverse or forward) checks, as a key of
    /// [`Router::via_fresh`]: a `no_` restriction's relation (forward and
    /// reverse searches share its array), or, with the top bit set, the
    /// index of a reverse restriction derived from an `only_` one (its own
    /// array). `None` for a forward `only_` restriction, whose array no
    /// search reverses. `shared` caches the relations of the network's `no_`
    /// restrictions with two or more via edges.
    fn via_key(
        net: &StreetNetwork,
        shared: &mut Option<HashSet<i64>>,
        reverse: bool,
        r: u32,
    ) -> Option<u64> {
        if !reverse {
            let rest = &net.restrictions[r as usize];
            return (!rest.only).then_some(rest.relation as u64);
        }
        let rest = &net.reverse_restrictions[r as usize];
        let shared = shared.get_or_insert_with(|| {
            net.restrictions
                .iter()
                .filter(|t| !t.only && t.via_edges.len() > 1)
                .map(|t| t.relation)
                .collect()
        });
        Some(if shared.contains(&rest.relation) {
            rest.relation as u64
        } else {
            (1 << 63) | u64::from(r)
        })
    }

    /// `Edge.traverse(s0, streetMode, req, timeCalculator)` from state
    /// `s0` (id `s0_id`, or `NONE` for a probe) onto directed edge `e`.
    /// Only the bicycle stress limit can differ on the starting probe.
    /// Keep the rest of the walking profile on the router.
    fn traverse_with(&mut self, s0: &St, s0_id: u32, e: usize, lts: i32) -> Option<St> {
        self.traverse_at(s0, s0_id, e, lts, None)
    }

    /// The instant after the turn but before walking the edge. For a
    /// directed edge the remaining cost is independent of the approach.
    fn walk_entry_ms(&self, before: &St, e: usize) -> i64 {
        before.millis()
            + if self.req.walk_intersections {
                self.foot_turn_ms(before, e)
            } else {
                0
            }
    }

    fn traverse_at(
        &mut self,
        s0: &St,
        s0_id: u32,
        e: usize,
        lts: i32,
        entry_ms: Option<i64>,
    ) -> Option<St> {
        let net = self.net;
        let vertex = if self.reverse {
            net.edge_from(e)
        } else {
            net.edge_to(e)
        } as u32;
        let tr = self.can_turn_from(s0, e as u32)?;
        let mut s1 = St {
            credit: 0,
            vertex,
            back_edge: e as i32,
            dur: s0.dur,
            dist: s0.dist,
            mode: self.mode,
            back: s0_id,
            tr: NONE,
        };
        // the progress carried on (an empty map is dropped), then the
        // restrictions starting on this edge
        if let Some(m) = tr {
            if !m.is_empty() {
                self.maps.push(m);
                s1.tr = (self.maps.len() - 1) as u32;
            }
        }
        self.start_turn_restriction(s0.mode, &mut s1);
        let flags = net.edge_flags[e];
        if s0.back_edge >= 0
            && s0.back != NONE
            && flags & LINK != 0
            && net.edge_flags[s0.back_edge as usize] & LINK != 0
        {
            return None;
        }
        let mut mode = self.mode;
        match mode {
            Mode::Walk => {
                if flags & ALLOWS_PEDESTRIAN == 0 {
                    return None;
                }
            }
            Mode::Bicycle => mode = bicycle_mode_on(flags, lts)?,
            Mode::Car => {
                if flags & ALLOWS_CAR == 0 {
                    return None;
                }
            }
        }
        s1.mode = mode;
        let len = net.pair_length_mm[e / 2];
        let speed = match mode {
            Mode::Car => cms_to_ms(net.edge_speed_cms[e]),
            m => self.req.speed(m),
        };
        let fixed = station_seconds(flags, len, (speed * 1000.) as i32);
        let factor = self.stair_factor(e);
        let mut trav = (f64::from(len) * factor / 1000.0 / f64::from(speed)).ceil() as i32;
        if mode != Mode::Car {
            if let Some(&k) = net.edge_slope.get(e) {
                // `MultistageTraversalTimeCalculator` with the slope costs
                trav = crate::elevation::sloped_seconds(trav, k);
            }
        }
        let turn = if s0.back_edge >= 0 && mode == Mode::Car {
            let (from, to) = if self.reverse {
                (e, s0.back_edge as usize)
            } else {
                (s0.back_edge as usize, e)
            };
            car_turn_cost(net.out_angle(from), net.in_angle(to))
        } else {
            0
        };
        if fixed > 0 {
            let duration = if self.req.rate.fractional() {
                net.pathway_ms(e, self.req.rate)
                    .unwrap_or(i64::from(fixed) * 1000)
            } else {
                i64::from(fixed) * 1000
            };
            (s1.dur, s1.credit) = ceiling(s0.millis() + duration);
        } else if self.mode == Mode::Walk && self.req.walk_intersections {
            let mut duration = partial_walk_ms(len, 0, speed, factor);
            if let Some(&k) = net.edge_slope.get(e) {
                duration = i64::from(crate::elevation::sloped_seconds(
                    duration.min(i64::from(i32::MAX)) as i32,
                    k,
                ));
            }
            (s1.dur, s1.credit) =
                ceiling(entry_ms.unwrap_or_else(|| self.walk_entry_ms(s0, e)) + duration.max(1));
        } else {
            // Whole-second street edges preserve any station fraction.
            s1.credit = s0.credit;
            s1.dur = s1.dur.saturating_add(trav.saturating_add(turn));
            if s1.dur == s0.dur {
                s1.dur = s1.dur.saturating_add(1);
            }
        }
        let advance = if flags & PATHWAY == 0 {
            len.max(1)
        } else {
            len
        };
        s1.dist = s0.dist.saturating_add(advance);
        Some(s1)
    }

    /// Record the next arena ID only if the new state survives. The
    /// caller appends that state immediately after a successful offer.
    fn admit(&mut self, candidate: &St) -> bool {
        let states = &self.states;
        let restrictions = &self.maps;
        let distance_limited = self.distance_limit_m > 0;
        let car_target = self.car.is_some();
        let dominates = |a: &St, b: &St| {
            if a.tr == NONE && b.tr == NONE {
                // A faster but longer prefix can exhaust the transfer budget.
                a.millis() <= b.millis() && (!distance_limited || a.dist <= b.dist)
            } else {
                // For a car heading to a destination, compare time only
                // inside identical turn restrictions. Keep distinct progress.
                a.tr != NONE
                    && b.tr != NONE
                    && restrictions[a.tr as usize] == restrictions[b.tr as usize]
                    && (!car_target || a.dur <= b.dur)
            }
        };
        self.at_edge
            .offer(candidate.back_edge as u32, states.len() as u32, |id| {
                let previous = &states[id as usize];
                if dominates(previous, candidate) {
                    Comparison::Reject
                } else if dominates(candidate, previous) {
                    Comparison::Replace
                } else {
                    Comparison::Incomparable
                }
            })
    }

    /// The estimate of a car search from vertex `v` to the destination
    /// `d`: seconds the car cannot beat on any path, so that the search is
    /// exact (an admissible estimate; the search keeps no closed set, a
    /// state that improves on one already expanded is expanded again, so
    /// it needs no more than that).
    ///
    /// A path from `v` to the destination drives `n` whole edges and a part
    /// of the destination's edge. Each edge takes `ceil(len / speed)`
    /// seconds, at least `len / vmax` and at least one second (a step
    /// that adds no time adds one), plus turn costs of 0 or more; edge
    /// lengths are haversines truncated to the millimetre, so they are at
    /// least their straight line less 1 mm each, that is
    /// at least `D - n` with `D` the straight line on the plane of
    /// [`CarBound`] in millimetres; the part of the destination's edge is
    /// rounded to the nearest second (half a second less at worst) and its
    /// length, measured on another plane and cut at the fixed-point split
    /// point, is at least its straight line less `m`, 1% of the edge's
    /// length and a metre. So the time `C >= (D - m - n) / vmax - 1/2`,
    /// and with `n <= C`, `C >= (D - m - vmax / 2) / (vmax + 1)`
    /// (millimetres and seconds), which is the straight-line estimate,
    /// rounded down.
    ///
    /// The landmark estimate: the path reaches the destination from one of
    /// the two vertices of its edge, `x`, and then adds the seconds of the
    /// partial edge `p(x)` (and a turn cost of 0 or more), so it takes at
    /// least `min over x of (lb(v, x) + p(x))` with `lb` the landmark
    /// bound (whole seconds on both sides, no rounding to allow for).
    fn car_estimate(&self, c: &CarEst, d: &Split, v: usize) -> i32 {
        let Some(bound) = c.bound else { return 0 };
        let speed = bound.speed_mm_s;
        if speed <= 0.0 {
            return 0;
        }
        let dlat = f64::from(d.fixed_lat) - f64::from(self.net.v_lat[v]);
        let dlon = f64::from(d.fixed_lon) - f64::from(self.net.v_lon[v]);
        let x = bound.mm_per_lon * dlon;
        let y = bound.mm_per_lat * dlat;
        let dist = (x * x + y * y).sqrt();
        let t = (dist - c.margin_mm - 0.5 * speed) / (speed + 1.0);
        let straight = if t > 0.0 { t as i32 } else { 0 };
        let lm = &bound.landmarks;
        let by_landmarks = c
            .ends
            .iter()
            .map(|&(row, p)| lm.lower_bound(v, row).saturating_add(p))
            .min()
            .unwrap_or(0);
        straight.max(by_landmarks)
    }

    /// `StreetRouter.route()`; a car search toward a destination uses an
    /// estimate that never overstates the time left (see
    /// [`Router::car_estimate`]) and returns the fastest route, where R5's
    /// estimate (at 2.22 m/s for cars) does not.
    pub(crate) fn route(&mut self, cancel: &crate::CancelToken) {
        if cancel.is_cancelled() {
            return;
        }
        if self.mode == Mode::Walk
            && self.dest.is_none()
            && self.target_vertex.is_none()
            && self.distance_limit_m == 0
            && self.time_limit > 0
        {
            if let (Some((stops, 0)), Some(origin)) = (self.stop_search, self.origin_split) {
                if self.req.walk_intersections
                    || (self.net.has_station_edges && self.req.rate.fractional())
                {
                    self.walk_timed_edges(stops, cancel);
                } else {
                    self.walk_stops(stops, origin.edge / 2, cancel);
                }
                return;
            }
        }
        self.route_edges::<false>(cancel)
    }

    /// A station walk is a separate tree. It cannot reach streets or
    /// change the direct walking time computed from a street projection.
    pub(crate) fn route_station(&mut self, cancel: &crate::CancelToken) {
        debug_assert!(self.origin_split.is_none() && self.stop_search.is_some());
        debug_assert!(!self.states.is_empty() && self.mode == Mode::Walk);
        self.station_walk = true;
        if !cancel.is_cancelled() {
            self.route_edges::<true>(cancel);
        }
    }

    pub(crate) fn is_station_walk(&self) -> bool {
        self.station_walk
    }

    fn route_edges<const STATION_ONLY: bool>(&mut self, cancel: &crate::CancelToken) {
        if let (Some(d), Mode::Car) = (self.dest, self.mode) {
            let net = self.net;
            let bound = net.car_bound();
            let len = f64::from(net.pair_length_mm[d.edge as usize / 2]);
            // the seconds `state_at_split` adds from each vertex of the
            // destination's edge, before the turn cost
            let partial = |edge: u32, dist_mm: i32| {
                let speed = self.speed_on(edge as usize, Mode::Car);
                let t = (f64::from(dist_mm) / 1000.0 / f64::from(speed) + 0.5).floor();
                if t.is_finite() && t > 0.0 {
                    t.min(f64::from(i32::MAX / 4)) as i32
                } else {
                    0
                }
            };
            let lm = &bound.landmarks;
            let ends = [
                (lm.row(d.vertex0 as usize), partial(d.edge, d.distance0_mm)),
                (
                    lm.row(d.vertex1 as usize),
                    partial(d.edge + 1, d.distance1_mm),
                ),
            ];
            self.car = Some(CarEst {
                bound: (!self.reverse).then_some(bound),
                margin_mm: 0.01 * len + 1000.0,
                ends,
            });
        } else if let Some(d) = self.dest {
            self.surface = plane::Bound::new(self, d);
        }
        let dist_limit_mm = if self.distance_limit_m > 0 {
            self.distance_limit_m.saturating_mul(1000)
        } else {
            i32::MAX
        };
        let time_limit = if self.time_limit > 0 {
            self.time_limit
        } else {
            i32::MAX
        };
        if let Some(d) = self.dest {
            if !STATION_ONLY
                && self.mode != Mode::Car
                && !self.reverse
                && self.origin_split.is_some()
                && self.target_vertex.is_none()
                && self.stop_search.is_none()
                && self.distance_limit_m == 0
                && !self.req.walk_intersections
                && !(self.net.has_station_edges && self.req.rate.fractional())
            {
                return self.direct_vertices(d, time_limit, cancel);
            }
        }
        let net = self.net;
        let mut polled = 0usize;
        while let Some((key, id)) = self.queue.poll() {
            polled += 1;
            // Do not consult the clock at every edge. The enclosing
            // dispatch discards any partial route once cancelled.
            if polled.is_multiple_of(1024) && cancel.is_cancelled() {
                return;
            }
            let s0 = self.states[id as usize].clone();
            if s0.back_edge >= 0
                && !self
                    .at_edge
                    .get(s0.back_edge as u32)
                    .is_some_and(|l| l.contains(&id))
            {
                continue;
            }
            // All remaining keys must bound arrival from below. A
            // straight line on the original map can overestimate a
            // journey through a station. Keep ties for reconstruction.
            if key > self.best_at_dest || (self.surface.is_some() && key >= time_limit) {
                break;
            }
            if self.target_vertex == Some(s0.vertex) {
                break;
            }
            if let Some((vertex_stop, min_time)) = self.stop_search {
                if let Some(stop) = vertex_stop.at(s0.vertex).filter(|_| s0.dur >= min_time) {
                    let e = self.stops.entry(stop).or_insert_with(|| {
                        self.stops_order.push(stop);
                        i32::MAX
                    });
                    if *e > s0.dur {
                        *e = s0.dur;
                    }
                }
            }
            if let Some(d) = self.dest {
                if s0.vertex == d.vertex0 || s0.vertex == d.vertex1 {
                    if let Some(at) = self.state_at_split(&d) {
                        if self.best_at_dest > at.dur {
                            self.best_at_dest = at.dur;
                        }
                    }
                }
            }
            let v = s0.vertex as usize;
            for e in net.edges(v, self.reverse) {
                if STATION_ONLY && net.edge_flags[e as usize] & PATHWAY == 0 {
                    continue;
                }
                let Some(s1) = self.traverse_with(&s0, id, e as usize, self.req.lts) else {
                    continue;
                };
                if s1.dist <= dist_limit_mm && s1.dur < time_limit && self.admit(&s1) {
                    let nid = self.push_state(s1);
                    self.offer(nid);
                }
            }
        }
    }

    fn arrivals(&self, edge: u32) -> Option<&[u32]> {
        if let Some(labels) = &self.timed {
            labels.get(self.net, self.reverse, edge)
        } else {
            self.at_edge.get(edge)
        }
    }

    /// The best state at the end of edge `e` (`getStateAtEdge`: the least
    /// time, ties to the later state).
    fn state_at_edge(&self, e: u32) -> Option<u32> {
        let list = self.arrivals(e)?;
        let mut best: Option<u32> = None;
        for &id in list {
            best = match best {
                Some(b) if self.states[b as usize].millis() < self.states[id as usize].millis() => {
                    Some(b)
                }
                _ => Some(id),
            };
        }
        best
    }

    /// `getStateAtVertex(v)`: over the edges into `v` (out of it in a
    /// reverse search), the least time, ties to the first edge.
    pub(crate) fn state_at_vertex(&self, v: u32) -> Option<u32> {
        if let Some(trace) = &self.replay {
            return trace.at(v);
        }
        if let Some(tree) = &self.walk_tree {
            return tree.at(v);
        }
        let net = self.net;
        let mut ret: Option<u32> = None;
        for e in net.edges(v as usize, !self.reverse) {
            let Some(id) = self.state_at_edge(e) else {
                continue;
            };
            ret = match ret {
                Some(r)
                    if self.states[r as usize].millis() <= self.states[id as usize].millis() =>
                {
                    Some(r)
                }
                _ => Some(id),
            };
        }
        ret
    }

    /// The candidate states of `getState(split)` (forward search), in R5's
    /// order: from the edges into `vertex0` onto the split edge, then from
    /// the edges into `vertex1` onto its reverse. The part of the edge is
    /// timed at the speed of the arriving state's mode, as R5 times it, but
    /// for a bicycle, which travels it as the direction allows
    /// ([`bicycle_end_mode`], as the travel-time matrices time it).
    /// Compare in place. The last candidate wins a millisecond tie.
    fn state_at_split(&mut self, split: &Split) -> Option<St> {
        let split = &self.cost_split(*split);
        let net = self.net;
        let mut best: Option<St> = None;
        for (edge, from_v, dist) in [
            (split.edge, split.vertex0, split.distance0_mm),
            (split.edge + 1, split.vertex1, split.distance1_mm),
        ] {
            if split.landing(net).is_some_and(|out| edge != out) {
                continue;
            }
            for inc in net.in_edges(from_v as usize) {
                // Turn checks can mutate restriction scratch space, never
                // the predecessor lists. Copy only the current state ID.
                let mut index = 0;
                while let Some(&id) = self.arrivals(inc).and_then(|list| list.get(index)) {
                    index += 1;
                    let s = self.states[id as usize].clone();
                    let distance = s.dist.saturating_add(dist);
                    if self.distance_limit_m > 0
                        && distance > self.distance_limit_m.saturating_mul(1000)
                    {
                        continue;
                    }
                    if self.can_turn_from(&s, edge).is_none() {
                        continue;
                    }
                    let turn = if s.mode == Mode::Car && s.back_edge >= 0 {
                        car_turn_cost(
                            net.out_angle(s.back_edge as usize),
                            net.in_angle(edge as usize),
                        )
                    } else {
                        0
                    };
                    // a bicycle travels the part as the edge allows (R5:
                    // by the mode of the state arriving at the vertex)
                    let mode = if self.mode == Mode::Bicycle {
                        self.end_mode(edge as usize)
                    } else {
                        s.mode
                    };
                    let speed = self.speed_on(edge as usize, mode);
                    let factor = self.stair_factor(edge as usize);
                    let trav = end_seconds(dist, factor, speed);
                    let (dur, credit) = if self.mode == Mode::Walk && self.req.walk_intersections {
                        let penalty = if dist > 0 && !self.at_vertex(split, from_v) {
                            self.foot_turn_ms(&s, edge as usize)
                        } else {
                            0
                        };
                        ceiling(
                            s.millis()
                                + penalty
                                + partial_walk_ms(dist, 0, speed, factor)
                                + walk_ms(split.distance_to_edge_mm, speed),
                        )
                    } else {
                        (s.dur.saturating_add(turn.saturating_add(trav)), 0)
                    };
                    let candidate = St {
                        credit,
                        vertex: u32::MAX,
                        back_edge: edge as i32,
                        dur,
                        dist: distance,
                        mode,
                        back: id,
                        tr: NONE,
                    };
                    if best
                        .as_ref()
                        .is_none_or(|b| candidate.millis() <= b.millis())
                    {
                        best = Some(candidate);
                    }
                }
            }
        }
        best
    }

    /// `getState(split)` after the search, kept in the arena: the id of
    /// the state at the destination, or `None` when unreachable.
    pub(crate) fn final_state(&mut self, split: &Split) -> Option<u32> {
        let s = self.state_at_split(split)?;
        Some(self.push_state(s))
    }

    /// The trip straight along the street segment from the origin's split
    /// `o` to the destination's split `d` when both meet the same segment
    /// (the same pair of edges), as the travel-time matrices take it; `None`
    /// when they meet different segments or the mode may not travel along
    /// the segment in the direction from `o` to `d`. Not one of R5's: its
    /// point-to-point search reaches the destination's split only from the
    /// two ends of its segment, so it goes to a corner and back.
    ///
    /// Seconds as the matrices count them: the walk off the street to `o`,
    /// then the length along the segment at the speed of the mode on the
    /// directed edge, each in whole seconds (`mm / (int)(speed * 1000)`);
    /// the walk off the street at `d` is not included (the caller adds it,
    /// as for a state the search reaches). The directed edge's permissions
    /// decide as on any other edge (`traverse_with`): a car needs
    /// `ALLOWS_CAR` on it (a one-way street against its direction has no
    /// such trip), at the edge's speed in that direction (the car matrices
    /// time the length at the forward direction's speed whatever the edge
    /// allows); a bicycle travels it as the partial edges at the start and
    /// end of a trip ([`bicycle_end_mode`], as the bicycle matrices do):
    /// ridden at the cycling speed where it may ride (permission and level
    /// of traffic stress), walked at the walking speed where it may not but
    /// walking is allowed, ridden where neither is allowed; on foot the
    /// edge must allow walking. Like the partial edges of the search's
    /// start and end, the length has no slope cost.
    pub(crate) fn along_segment(&self, o: &Split, d: &Split) -> Option<AlongSegment> {
        if self.reverse || o.edge != d.edge || o.vertex0 != d.vertex0 {
            return None;
        }
        let net = self.net;
        let o = self.cost_split(*o);
        let d = self.cost_split(*d);
        let forward = d.distance0_mm >= o.distance0_mm;
        let e = if forward { o.edge } else { o.edge + 1 } as usize;
        let flags = net.edge_flags[e];
        let mode = match self.mode {
            Mode::Walk => {
                if flags & ALLOWS_PEDESTRIAN == 0 {
                    return None;
                }
                Mode::Walk
            }
            Mode::Bicycle => bicycle_end_mode(flags, self.req.lts),
            Mode::Car => {
                if flags & ALLOWS_CAR == 0 {
                    return None;
                }
                Mode::Car
            }
        };
        let on_mms = (self.speed_on(e, mode) * 1000.0f32) as i32;
        let walk_mms = (self.req.walk * 1000.0f32) as i32;
        if on_mms <= 0 || walk_mms <= 0 {
            return None;
        }
        let along_mm = (d.distance0_mm - o.distance0_mm).abs();
        let factor = self.stair_factor(e);
        Some(AlongSegment {
            edge: e as u32,
            mode,
            dur: if self.mode == Mode::Walk && self.req.walk_intersections {
                ceiling(
                    walk_ms(o.distance_to_edge_mm, self.req.walk)
                        + partial_walk_ms(along_mm, 0, self.req.walk, factor)
                        + walk_ms(d.distance_to_edge_mm, self.req.walk),
                )
                .0
            } else {
                let along = if factor == 1.0 {
                    along_mm / on_mms
                } else {
                    // Match the integer speed of the unit-cost calculation.
                    (f64::from(along_mm) * factor / f64::from(on_mms)) as i32
                };
                (o.distance_to_edge_mm / walk_mms).saturating_add(along)
            },
        })
    }

    /// The states of the path ending at `id`, first to last.
    pub(crate) fn path(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = id;
        while cur != NONE {
            out.push(cur);
            cur = self.states[cur as usize].back;
        }
        out.reverse();
        out
    }

    /// The stops a stop search reached, by seconds.
    pub(crate) fn reached_stops(&self) -> &HashMap<u32, i32> {
        &self.stops
    }
}

#[cfg(test)]
mod tests;
