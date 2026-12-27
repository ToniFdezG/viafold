// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Street travel-time matrix by contraction hierarchy.
//!
//! The street search of [`super::router`] is a Dijkstra over directed-edge
//! states with integer costs: leaving edge `e` by arc `a` costs
//! `max(1, a.step + turn(e, a))` seconds (the turn cost only for cars), and
//! two LINK edges in a row are not allowed. Without turn restrictions that
//! is a plain shortest-path problem, so a contraction hierarchy (CH) gives
//! the same times exactly:
//!
//! * cars search the edge graph itself (one node per directed edge, one arc
//!   per allowed turn), because the turn cost depends on the pair of edges;
//! * walking and cycling costs do not depend on the edge arrived by, so they
//!   search the vertices, with a second node `v'` for a vertex reached by a
//!   LINK edge, from which only non-LINK edges leave (the R5 rule against
//!   two connectors in a row).
//!
//! The query is RPHAST: the hierarchy restricted to what the destinations'
//! vertices can be reached from, an upward search from each origin, then a
//! sweep of the restricted nodes from the highest rank down, several
//! origins at once.
//!
//! The plain search keeps a state only below the time limit, except the two
//! start states. Times only grow along a path (every step costs at least 1
//! second), so the vertex times it ends with are those of the unlimited
//! search where below the limit, and otherwise only the start state that
//! ends at that vertex (see [`vertex_time`]).
//!
//! A hierarchy depends only on its graph, so the network keeps the ones it
//! builds ([`Cache`]): the car one, which depends on nothing but the
//! network, and a few for walking and cycling, whose graphs also depend on
//! the speeds (and, cycling, on `max_lts`). A network's arrays do not
//! change once anything can route on it (see the invariant on
//! [`StreetNetwork`]'s fields), so a kept hierarchy is never stale; the
//! one function that changes a built network, `TransitLayer::link_stops`,
//! drops the kept hierarchies all the same.

use super::link::{find_split, link_points, Split};
use super::router::{
    car_turn_cost, start_states, time_to_point, worker_threads, Mode, ModeGraph, RouteParams,
    Search, StreetEngine,
};
use super::StreetNetwork;
use crate::{CancelToken, RouteError};
use contract::Hierarchy;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::{Arc, Mutex, MutexGuard};

mod contract;

/// No node, or no time.
const NONE: u32 = u32::MAX;

/// Origins swept together.
const LANES: usize = 8;

/// Hierarchies kept for walking and cycling (different speeds or
/// `max_lts`), besides the one for cars.
const KEPT_OTHER: usize = 3;

/// What a mode's graph depends on besides the network: the speeds as the
/// search holds them (`f32` bits) and, cycling, `max_lts`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Car,
    Walk { walk: u32 },
    Bicycle { walk: u32, bike: u32, max_lts: i32 },
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ms = f32::from_bits;
        match *self {
            Key::Car => write!(f, "car"),
            Key::Walk { walk } => write!(f, "walk {} m/s", ms(walk)),
            Key::Bicycle {
                walk,
                bike,
                max_lts,
            } => write!(
                f,
                "bicycle {} m/s, walk {} m/s, max_lts {max_lts}",
                ms(bike),
                ms(walk)
            ),
        }
    }
}

impl Key {
    fn of(g: &ModeGraph, max_lts: i32) -> Self {
        match g.mode {
            Mode::Car => Key::Car,
            Mode::Walk => Key::Walk {
                walk: g.sp.walk.to_bits(),
            },
            Mode::Bicycle => Key::Bicycle {
                walk: g.sp.walk.to_bits(),
                bike: g.sp.bike.to_bits(),
                max_lts,
            },
        }
    }
}

/// A hierarchy, and how origins and destinations map onto its nodes.
struct Entry {
    key: Key,
    /// The graph contracted, its arcs dropped once contracted.
    problem: Problem,
    n_arcs: usize,
    h: Hierarchy,
    /// The network's, to choose between this and the plain search.
    extent: Extent,
}

impl Entry {
    /// Contract `problem`; `None` when cancelled first.
    fn build(
        key: Key,
        mut problem: Problem,
        extent: Extent,
        n_threads: usize,
        cancel: &CancelToken,
    ) -> Option<Self> {
        let h = Hierarchy::build(problem.n, &problem.arcs, n_threads, cancel)?;
        let n_arcs = problem.arcs.len();
        problem.arcs = Vec::new();
        Some(Entry {
            key,
            problem,
            n_arcs,
            h,
            extent,
        })
    }

    /// Memory held, in bytes.
    fn bytes(&self) -> usize {
        4 * self.problem.link_node.len() + self.h.bytes()
    }
}

/// The size of a network, for guessing how much of it one search reaches.
#[derive(Debug, Clone, Copy)]
struct Extent {
    /// Area of the bounding box of the street edges (connectors apart),
    /// square metres.
    area: f64,
    /// Top car speed, m/s.
    car_speed: f64,
}

impl Extent {
    fn of(net: &StreetNetwork) -> Self {
        let car_speed = net
            .edge_speed_cms
            .iter()
            .map(|&s| f64::from(s) / 100.0)
            .fold(0.0, f64::max);
        // Only the ends of street edges. Transit stops too far from any
        // street stay as loose vertices, and the others hang on connectors
        // that may be long: a feed that covers more than the street extract
        // would stretch the box well beyond the streets.
        let ends = || {
            (0..net.pair_from.len())
                .filter(|&i| net.edge_flags[2 * i] & super::flags::LINK == 0)
                .flat_map(|i| [net.pair_from[i] as usize, net.pair_to[i] as usize])
        };
        let (Some(lat0), Some(lat1), Some(lon0), Some(lon1)) = (
            ends().map(|v| net.v_lat[v]).min(),
            ends().map(|v| net.v_lat[v]).max(),
            ends().map(|v| net.v_lon[v]).min(),
            ends().map(|v| net.v_lon[v]).max(),
        ) else {
            return Extent {
                area: 0.0,
                car_speed,
            };
        };
        let (lat0, lat1, lon0, lon1) = (&lat0, &lat1, &lon0, &lon1);
        const M_PER_UNIT: f64 = 111_195.0e-7; // metres per 1e-7 degree of latitude
        let mid = (f64::from(*lat0) + f64::from(*lat1)) * 0.5e-7;
        let height = (f64::from(*lat1) - f64::from(*lat0)) * M_PER_UNIT;
        let width = (f64::from(*lon1) - f64::from(*lon0)) * M_PER_UNIT * mid.to_radians().cos();
        Extent {
            area: height * width,
            car_speed,
        }
    }

    /// A rough share of the network one search within `limit_s` seconds
    /// reaches, at most 1: a circle of the farthest the mode can go against
    /// the bounding box.
    fn share(&self, g: &ModeGraph, limit_s: f64) -> f64 {
        let speed = match g.mode {
            Mode::Walk => f64::from(g.sp.walk),
            Mode::Bicycle => f64::from(g.sp.bike.max(g.sp.walk)),
            Mode::Car => self.car_speed,
        };
        let r = speed * limit_s;
        let share = std::f64::consts::PI * r * r / self.area;
        if share.is_finite() {
            share.min(1.0)
        } else {
            1.0
        }
    }
}

/// What a [`Cache`] holds: the hierarchies, most recently used first.
#[derive(Default)]
struct Kept {
    entries: Vec<Arc<Entry>>,
    /// Per graph without a hierarchy, the work its matrices have cost by
    /// plain search so far (origins times the share of the network a
    /// search reaches; see [`wanted`]), most recent first.
    searched: Vec<(Key, f64)>,
}

/// Graphs whose search work is remembered.
const SEARCHED: usize = 8;

/// The hierarchies a [`StreetNetwork`] keeps. They are built from the
/// network's arrays, which never change once the network can be routed on
/// (see the invariant on [`StreetNetwork`]'s fields), so a kept hierarchy
/// stays valid for the network's whole life. Clones share the hierarchies,
/// which never change once built.
#[derive(Default)]
pub(crate) struct Cache(Mutex<Kept>);

impl Cache {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        // nothing panics while holding the lock, but a poisoned list is
        // still a valid one
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The hierarchy kept for `key`, marked the most recently used.
    fn get(&self, key: Key) -> Option<Arc<Entry>> {
        let mut k = self.lock();
        let i = k.entries.iter().position(|e| e.key == key)?;
        let e = k.entries.remove(i);
        k.entries.insert(0, Arc::clone(&e));
        Some(e)
    }

    /// The work matrices on `key`'s graph have cost by plain search.
    fn searched(&self, key: Key) -> f64 {
        let k = self.lock();
        k.searched.iter().find(|s| s.0 == key).map_or(0.0, |s| s.1)
    }

    /// Count `work` more of it.
    fn add_searched(&self, key: Key, work: f64) {
        let mut k = self.lock();
        let before = match k.searched.iter().position(|s| s.0 == key) {
            Some(i) => k.searched.remove(i).1,
            None => 0.0,
        };
        k.searched.insert(0, (key, before + work));
        k.searched.truncate(SEARCHED);
    }

    /// Keep `e` in place of any other for its key, dropping the least
    /// recently used walking and cycling ones beyond [`KEPT_OTHER`].
    fn put(&self, e: Arc<Entry>) {
        let mut k = self.lock();
        k.searched.retain(|s| s.0 != e.key);
        k.entries.retain(|x| x.key != e.key);
        k.entries.insert(0, e);
        let mut other = 0;
        k.entries.retain(|x| {
            if x.key == Key::Car {
                return true;
            }
            other += 1;
            other <= KEPT_OTHER
        });
    }
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        let k = self.lock();
        Cache(Mutex::new(Kept {
            entries: k.entries.clone(),
            searched: k.searched.clone(),
        }))
    }
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let k = self.lock();
        let mut l = f.debug_list();
        for e in &k.entries {
            l.entry(&format_args!(
                "{:?}: {} nodes, {} arcs, {} shortcuts, {} rounds, {} bytes",
                e.key,
                e.h.n(),
                e.n_arcs,
                e.h.shortcuts,
                e.h.rounds,
                e.bytes()
            ));
        }
        l.finish()
    }
}

/// Whether to compute a matrix by hierarchy, given whether one is kept for
/// its graph and the rough `share` of the network one search reaches
/// ([`Extent::share`]).
///
/// One is built only for enough origins to pay for the contraction: those
/// of this call together with those of the earlier calls on the same graph
/// that went by plain search (`searched`, in origins times share), so that
/// many small matrices, such as the blocks of one large matrix computed by
/// separate copies of the network, end up building it too, having spent on
/// searches at most what it costs. On the Porto Alegre sample, where a search reaches most of the
/// network, the plain search costs about as much from 60 (cycling) to 310
/// (car) origins at one thread, and from 140 to 600 at four, where it gains
/// more from the threads than the contraction does; the thresholds follow
/// that. A search that reaches a smaller share costs that much less, while
/// the contraction does not, so the thresholds grow by `1 / share`.
///
/// A kept one costs a query only, a fixed part (a few tenths of a
/// millisecond on the whole of Porto Alegre) plus a sweep per eight
/// origins, and is faster than the plain search unless the searches are
/// very short: a few origins, or a few minutes on foot or by bike on a
/// large network (on the whole city, all 1,536 points with a 10-minute
/// walk took 1.3 to 1.5 times as long). It is used when a search reaches
/// at least 5% of the network, or the origins together twice the network.
fn wanted(
    engine: StreetEngine,
    mode: Mode,
    kept: bool,
    n_origins: usize,
    n_threads: usize,
    searched: f64,
    share: impl FnOnce() -> f64,
) -> bool {
    match engine {
        StreetEngine::Search => false,
        StreetEngine::Hierarchy => true,
        StreetEngine::Auto => {
            let share = share();
            if kept {
                return share >= 0.05 || n_origins as f64 * share >= 2.0;
            }
            let threads = worker_threads(n_threads, n_origins) as f64;
            let at_one_thread = if mode == Mode::Car { 320.0 } else { 150.0 };
            searched + n_origins as f64 * share >= at_one_thread * threads.sqrt()
        }
    }
}

/// The searched graph: nodes, arcs `(from, to, seconds)`, and how origins
/// and destinations map onto nodes.
struct Problem {
    n: usize,
    arcs: Vec<(u32, u32, u32)>,
    /// Vertex mode: the LINK copy `v'` of each vertex, or `NONE`.
    link_node: Vec<u32>,
    car: bool,
}

impl Problem {
    fn new(net: &StreetNetwork, g: &ModeGraph) -> Self {
        if g.mode == Mode::Car {
            Self::edges(net, g)
        } else {
            Self::vertices(net, g)
        }
    }

    /// One node per directed edge; an arc per turn the search may take.
    fn edges(net: &StreetNetwork, g: &ModeGraph) -> Self {
        let mut arcs = Vec::new();
        for e in 0..net.n_edges() {
            let e_link = net.edge_flags[e] & super::flags::LINK != 0;
            let out_deg = net.out_angle(e);
            for a in g.arcs(net, net.edge_to(e)) {
                if a.step < 0 || (a.link && e_link) {
                    continue;
                }
                let w = (a.step + car_turn_cost(out_deg, i32::from(a.in_deg))).max(1);
                arcs.push((e as u32, a.edge, w as u32));
            }
        }
        Problem {
            n: net.n_edges(),
            arcs,
            link_node: Vec::new(),
            car: true,
        }
    }

    /// One node per vertex, plus `v'` for a vertex some usable LINK edge
    /// enters: LINK edges lead to `v'`, and only non-LINK edges leave it.
    fn vertices(net: &StreetNetwork, g: &ModeGraph) -> Self {
        let nv = net.n_vertices();
        let mut link_node = vec![NONE; nv];
        let mut n = nv;
        for v in 0..nv {
            for a in g.arcs(net, v) {
                if a.step >= 0 && a.link && link_node[a.to as usize] == NONE {
                    link_node[a.to as usize] = n as u32;
                    n += 1;
                }
            }
        }
        let mut arcs = Vec::new();
        for v in 0..nv {
            for a in g.arcs(net, v) {
                if a.step < 0 {
                    continue;
                }
                let w = a.step.max(1) as u32;
                let to = if a.link {
                    link_node[a.to as usize]
                } else {
                    a.to
                };
                arcs.push((v as u32, to, w));
                if !a.link && link_node[v] != NONE {
                    arcs.push((link_node[v], to, w));
                }
            }
        }
        Problem {
            n,
            arcs,
            link_node,
            car: false,
        }
    }

    /// The node holding the time at the end of edge `e`.
    fn node_of_edge(&self, net: &StreetNetwork, e: usize) -> u32 {
        if self.car {
            return e as u32;
        }
        let v = net.edge_to(e);
        if net.edge_flags[e] & super::flags::LINK != 0 && self.link_node[v] != NONE {
            self.link_node[v]
        } else {
            v as u32
        }
    }

    /// The nodes whose least time is a vertex's time.
    fn vertex_nodes(&self, net: &StreetNetwork, v: usize, out: &mut Vec<u32>) {
        if self.car {
            out.extend_from_slice(net.in_edges(v));
        } else {
            out.push(v as u32);
            if self.link_node[v] != NONE {
                out.push(self.link_node[v]);
            }
        }
    }
}

/// The hierarchy restricted to the nodes some destination node can be
/// reached from going down (RPHAST target selection), numbered from 0 in
/// sweep order.
struct Restricted {
    /// Hierarchy id to restricted index, or `NONE`.
    local: Vec<u32>,
    off: Vec<u32>,
    /// Downward arcs into each restricted node: `(restricted from, seconds)`.
    arcs: Vec<(u32, u32)>,
}

impl Restricted {
    fn new(h: &Hierarchy, seeds: &[u32]) -> Self {
        let n = h.n();
        let mut mark = vec![false; n];
        let mut stack: Vec<u32> = Vec::new();
        for &s in seeds {
            if !mark[s as usize] {
                mark[s as usize] = true;
                stack.push(s);
            }
        }
        while let Some(v) = stack.pop() {
            let v = v as usize;
            for &(u, _) in &h.down[h.down_off[v] as usize..h.down_off[v + 1] as usize] {
                if !mark[u as usize] {
                    mark[u as usize] = true;
                    stack.push(u);
                }
            }
        }
        let mut local = vec![NONE; n];
        let mut m = 0u32;
        for (i, &k) in mark.iter().enumerate() {
            if k {
                local[i] = m;
                m += 1;
            }
        }
        let mut off = Vec::with_capacity(m as usize + 1);
        off.push(0);
        let mut arcs = Vec::new();
        for (v, &k) in mark.iter().enumerate() {
            if k {
                for &(u, w) in &h.down[h.down_off[v] as usize..h.down_off[v + 1] as usize] {
                    arcs.push((local[u as usize], w));
                }
                off.push(arcs.len() as u32);
            }
        }
        Restricted { local, off, arcs }
    }

    fn m(&self) -> usize {
        self.off.len() - 1
    }
}

/// Per-thread query scratch.
struct Query {
    /// Upward search: time per hierarchy id.
    dist: Vec<u32>,
    touched: Vec<u32>,
    heap: BinaryHeap<Reverse<(u32, u32)>>,
    /// Sweep: time per restricted node, one lane per origin.
    lanes: Vec<[u32; LANES]>,
}

impl Query {
    fn new(h: &Hierarchy, r: &Restricted) -> Self {
        Query {
            dist: vec![NONE; h.n()],
            touched: Vec::new(),
            heap: BinaryHeap::new(),
            lanes: vec![[NONE; LANES]; r.m()],
        }
    }

    /// Upward search from the start nodes (hierarchy ids), states kept
    /// below `limit` only; writes the times reached into `lane`.
    fn upward(
        &mut self,
        h: &Hierarchy,
        r: &Restricted,
        starts: &[(u32, u32)],
        limit: u32,
        lane: usize,
    ) {
        for &v in &self.touched {
            self.dist[v as usize] = NONE;
        }
        self.touched.clear();
        self.heap.clear();
        for &(s, t) in starts {
            if t < limit && t < self.dist[s as usize] {
                if self.dist[s as usize] == NONE {
                    self.touched.push(s);
                }
                self.dist[s as usize] = t;
                self.heap.push(Reverse((t, s)));
            }
        }
        while let Some(Reverse((d, u))) = self.heap.pop() {
            let uu = u as usize;
            if d > self.dist[uu] {
                continue;
            }
            let l = r.local[uu];
            if l != NONE {
                self.lanes[l as usize][lane] = d;
            }
            for &(v, w) in &h.up[h.up_off[uu] as usize..h.up_off[uu + 1] as usize] {
                let nd = d.saturating_add(w);
                if nd < limit && nd < self.dist[v as usize] {
                    if self.dist[v as usize] == NONE {
                        self.touched.push(v);
                    }
                    self.dist[v as usize] = nd;
                    self.heap.push(Reverse((nd, v)));
                }
            }
        }
    }

    /// Down the restricted hierarchy, highest rank first: every node takes
    /// the least of its own time and those of the arcs into it.
    fn sweep(&mut self, r: &Restricted) {
        for i in 0..r.m() {
            let mut d = self.lanes[i];
            for &(j, w) in &r.arcs[r.off[i] as usize..r.off[i + 1] as usize] {
                let dj = self.lanes[j as usize];
                for k in 0..LANES {
                    d[k] = d[k].min(dj[k].saturating_add(w));
                }
            }
            self.lanes[i] = d;
        }
    }
}

/// The plain search's two start states from an origin split.
type Starts = [(usize, i32); 2];

/// A vertex's time as the plain search leaves it: `best`, the least time
/// of the nodes ending at it in the unlimited search, when below `limit`;
/// otherwise only a start state ending at it, whose time is never checked
/// against the limit (and which nothing below the limit improved).
fn vertex_time(net: &StreetNetwork, v: usize, best: u32, limit: u32, starts: &Starts) -> i32 {
    let mut t = if best < limit { best as i32 } else { i32::MAX };
    for &(e, s) in starts {
        if net.edge_to(e) == v {
            t = t.min(s);
        }
    }
    t
}

/// An edge's time as the plain search leaves it in `edge_time`: `best`,
/// its node's least time in the unlimited search, when below `limit`, and
/// otherwise only a start state on it (see [`vertex_time`]).
fn edge_time(e: usize, best: u32, limit: u32, starts: &Starts) -> i32 {
    let mut t = if best < limit { best as i32 } else { i32::MAX };
    for &(s, ts) in starts {
        if s == e {
            t = t.min(ts);
        }
    }
    t
}

/// A hierarchy restricted to the times of some vertices.
struct Prepared<'a> {
    net: &'a StreetNetwork,
    g: &'a ModeGraph,
    e: &'a Entry,
    r: Restricted,
    /// The target vertices, and the restricted nodes holding each one's
    /// time: `local[node_off[i]..node_off[i + 1]]` for `vertices[i]`.
    vertices: Vec<u32>,
    node_off: Vec<u32>,
    local: Vec<u32>,
}

impl<'a> Prepared<'a> {
    fn new(net: &'a StreetNetwork, g: &'a ModeGraph, e: &'a Entry, mut vertices: Vec<u32>) -> Self {
        vertices.sort_unstable();
        vertices.dedup();
        let mut node_off = vec![0u32];
        let mut nodes = Vec::new();
        for &v in &vertices {
            e.problem.vertex_nodes(net, v as usize, &mut nodes);
            node_off.push(nodes.len() as u32);
        }
        let seeds: Vec<u32> = nodes.iter().map(|&x| e.h.id[x as usize]).collect();
        let r = Restricted::new(&e.h, &seeds);
        let local = seeds.iter().map(|&s| r.local[s as usize]).collect();
        Prepared {
            net,
            g,
            e,
            r,
            vertices,
            node_off,
            local,
        }
    }

    /// Search from up to [`LANES`] origins at once; afterwards
    /// [`Prepared::time`] reads each one's vertex times.
    fn search(
        &self,
        q: &mut Query,
        origins: &[Option<Split>],
        limit: u32,
    ) -> [Option<Starts>; LANES] {
        let mut starts = [None; LANES];
        for lane in q.lanes.iter_mut() {
            *lane = [NONE; LANES];
        }
        for (k, o) in origins.iter().enumerate() {
            let Some(o) = o else { continue };
            let st = start_states(self.net, self.g, o);
            // never negative: lengths and speeds are not
            debug_assert!(st.iter().all(|&(_, t)| t >= 0));
            let nodes = st.map(|(e, t)| {
                (
                    self.e.h.id[self.e.problem.node_of_edge(self.net, e) as usize],
                    t as u32,
                )
            });
            q.upward(&self.e.h, &self.r, &nodes, limit, k);
            starts[k] = Some(st);
        }
        q.sweep(&self.r);
        starts
    }

    /// Time at target vertex `i` from the origin in `lane`, as the plain
    /// search would leave it in `vertex_time`.
    fn time(&self, q: &Query, lane: usize, i: usize, limit: u32, starts: &Starts) -> i32 {
        let mut best = NONE;
        for &l in &self.local[self.node_off[i] as usize..self.node_off[i + 1] as usize] {
            best = best.min(q.lanes[l as usize][lane]);
        }
        vertex_time(self.net, self.vertices[i] as usize, best, limit, starts)
    }

    /// Cars: `(edge, time)` at the end of every edge into target vertex
    /// `i` from the origin in `lane`, as the plain search would leave them
    /// in `edge_time`.
    fn edge_times(
        &self,
        q: &Query,
        lane: usize,
        i: usize,
        limit: u32,
        starts: &Starts,
        mut f: impl FnMut(usize, i32),
    ) {
        debug_assert!(self.e.problem.car);
        let v = self.vertices[i] as usize;
        let locals = &self.local[self.node_off[i] as usize..self.node_off[i + 1] as usize];
        for (&e, &l) in self.net.in_edges(v).iter().zip(locals) {
            let e = e as usize;
            f(e, edge_time(e, q.lanes[l as usize][lane], limit, starts));
        }
    }
}

/// The hierarchy for `g` kept with the network or, when there is none
/// and `wanted` says so, a new one, kept for later calls. `Ok(None)`:
/// compute this matrix by plain search.
fn hierarchy(
    net: &StreetNetwork,
    g: &ModeGraph,
    n_origins: usize,
    params: &RouteParams,
) -> Result<Option<Arc<Entry>>, RouteError> {
    // R5's turn-restriction handling depends on the order equal times
    // leave its queue: that search stays as it is.
    if g.java_order || params.engine == StreetEngine::Search {
        return Ok(None);
    }
    let key = Key::of(g, params.max_lts);
    let kept = net.hierarchies.get(key);
    let mut extent = kept.as_ref().map(|e| e.extent);
    let limit_s = f64::from(params.max_trip_duration) * 60.0;
    let auto = params.engine == StreetEngine::Auto;
    let searched = if auto && kept.is_none() {
        net.hierarchies.searched(key)
    } else {
        0.0
    };
    let mut share = None;
    let use_it = wanted(
        params.engine,
        g.mode,
        kept.is_some(),
        n_origins,
        params.n_threads,
        searched,
        || {
            let s = extent
                .get_or_insert_with(|| Extent::of(net))
                .share(g, limit_s);
            share = Some(s);
            s
        },
    );
    if kept.is_some() || !use_it {
        if kept.is_none() {
            if let Some(s) = share {
                net.hierarchies.add_searched(key, n_origins as f64 * s);
            }
        }
        return Ok(kept.filter(|_| use_it));
    }
    let threads = worker_threads(params.n_threads, usize::MAX);
    let problem = Problem::new(net, g);
    let extent = extent.unwrap_or_else(|| Extent::of(net));
    let e =
        Entry::build(key, problem, extent, threads, &params.cancel).ok_or(RouteError::Cancelled)?;
    let e = Arc::new(e);
    net.hierarchies.put(Arc::clone(&e));
    Ok(Some(e))
}

/// The street travel-time matrix of
/// [`super::router::street_travel_time_matrix`]
/// by contraction hierarchy, or `None` when the plain search should
/// compute it (see [`wanted`]).
pub(super) fn travel_time_matrix(
    net: &StreetNetwork,
    g: &ModeGraph,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    params: &RouteParams,
) -> Option<Result<Vec<Option<u32>>, RouteError>> {
    let nd = destinations.len();
    if origins.is_empty() || nd == 0 {
        return None; // nothing to compute
    }
    let e = match hierarchy(net, g, origins.len(), params) {
        Ok(Some(e)) => e,
        Ok(None) => return None,
        Err(err) => return Some(Err(err)),
    };
    Some(matrix(net, g, &e, origins, destinations, params))
}

/// The matrix by the hierarchy `e` of `g`.
fn matrix(
    net: &StreetNetwork,
    g: &ModeGraph,
    e: &Entry,
    origins: &[(f64, f64)],
    destinations: &[(f64, f64)],
    params: &RouteParams,
) -> Result<Vec<Option<u32>>, RouteError> {
    let mode = g.mode;
    let car = mode == Mode::Car;
    let m = params.max_trip_duration;
    let limit = (m * 60) as u32;
    let nd = destinations.len();
    let mut out = vec![None; origins.len() * nd];
    let cancel = &params.cancel;
    let dest_splits = link_points(
        net,
        destinations.len(),
        |j| destinations[j],
        mode,
        params.n_threads,
        cancel,
    )
    .ok_or(RouteError::Cancelled)?;
    let vertices = dest_splits
        .iter()
        .flatten()
        .flat_map(|d| [d.vertex0, d.vertex1])
        .collect();
    let p = Prepared::new(net, g, e, vertices);
    cancel.check()?;
    let n_threads = worker_threads(params.n_threads, origins.len().div_ceil(LANES));
    // Each worker takes the next LANES origins' rows of `out`.
    let batches = Mutex::new(out.chunks_mut(nd * LANES).enumerate());
    crate::sys::scoped(0..n_threads, |_| {
        let mut q = Query::new(&p.e.h, &p.r);
        let mut search = Search::new(net);
        let mut scratch = Vec::new();
        let mut splits = [None; LANES];
        while !cancel.is_cancelled() {
            let next = batches.lock().expect("batch queue").next();
            let Some((b, rows)) = next else { break };
            for (k, s) in splits.iter_mut().enumerate() {
                *s = origins
                    .get(b * LANES + k)
                    .and_then(|&(lat, lon)| find_split(net, lat, lon, mode, &mut scratch));
            }
            let starts = p.search(&mut q, &splits, limit);
            for (k, row) in rows.chunks_mut(nd).enumerate() {
                let (Some(o), Some(st)) = (&splits[k], &starts[k]) else {
                    continue;
                };
                // The destination times read `vertex_time` (cars: the
                // `edge_time` of the edges into those vertices) as after a
                // plain search from this origin.
                for (i, &v) in p.vertices.iter().enumerate() {
                    if car {
                        p.edge_times(&q, k, i, limit, st, |e, t| search.edge_time[e] = t);
                    } else {
                        search.vertex_time[v as usize] = p.time(&q, k, i, limit, st);
                    }
                }
                for (j, d) in dest_splits.iter().enumerate() {
                    let Some(d) = d else { continue };
                    if let Some(secs) = time_to_point(net, g, o, d, &search) {
                        let minutes = secs / 60;
                        if minutes <= i64::from(m) {
                            row[j] = Some(minutes as u32);
                        }
                    }
                }
                for &v in &p.vertices {
                    if car {
                        for &e in net.in_edges(v as usize) {
                            search.edge_time[e as usize] = i32::MAX;
                        }
                    } else {
                        search.vertex_time[v as usize] = i32::MAX;
                    }
                }
            }
        }
    });
    cancel.check()?;
    Ok(out)
}
