// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Search a street network with separate costs for arrival over a connector
//! and a regular street. Point access reads individual labels. Searches
//! that enumerate results also record first visits in discovery order.

use super::{
    labels::Label,
    pending::{Pending, Seconds},
    Labels, Pages,
};
use crate::street::{
    flags::{ALLOWS_PEDESTRIAN, LINK},
    link::Split,
    router::{split_starts, start_states, walk_edge_seconds, walk_to_point, ModeGraph, RadixHeap},
    StreetNetwork,
};

/// Match the polling cadence of the point-to-point street search.
pub(crate) const CHECK_INTERVAL: usize = 1024;

/// Street time policy and cancellation for the current matrix.
pub(crate) struct AccessLimits {
    pub(crate) speed_mps: f32,
    pub(crate) seconds: i32,
    pub(crate) cancel: crate::CancelToken,
}

pub(crate) struct Frontier<D, Q = RadixHeap> {
    pub(crate) best: D,
    heap: Q,
}

impl<D: Labels, Q: Pending> Frontier<D, Q> {
    pub(crate) fn new(net: &StreetNetwork) -> Self {
        Self {
            best: D::new(net.n_vertices()),
            heap: Q::default(),
        }
    }

    pub(crate) fn distance(&self, vertex: u32) -> i32 {
        let [a, b] = self.best[vertex as usize];
        let cost = a.min(b);
        if cost == D::Value::UNREACHED {
            i32::MAX
        } else {
            cost.into()
        }
    }

    pub(crate) fn relax<const REVERSE: bool>(
        &mut self,
        net: &StreetNetwork,
        pending: impl Iterator<Item = (usize, i32, bool)>,
        radius: i32,
        mut cost: impl FnMut(usize) -> i32,
        reached: impl FnMut(u32),
        cancelled: impl FnMut() -> bool,
    ) {
        self.expand::<REVERSE>(
            net,
            pending,
            radius,
            |e| pedestrian(net, e).then(|| cost(e)),
            reached,
            cancelled,
        );
    }

    /// Only a connector state changes which outgoing edges are legal.
    /// The caller assigns a price or rejects a directed edge.
    fn expand<const REVERSE: bool>(
        &mut self,
        net: &StreetNetwork,
        mut pending: impl Iterator<Item = (usize, i32, bool)>,
        radius: i32,
        mut cost: impl FnMut(usize) -> Option<i32>,
        mut reached: impl FnMut(u32),
        mut cancelled: impl FnMut() -> bool,
    ) {
        self.heap.begin(radius);
        let mut examined = 0_usize;
        let mut state = pending.next();
        'search: while let Some((v, d, link)) = state.take() {
            for edge in net.edges(v, REVERSE) {
                // Check even rejected edges. The constant callback in
                // distance searches lets the compiler omit the counter.
                examined = examined.wrapping_add(1);
                if examined.is_multiple_of(CHECK_INTERVAL) && cancelled() {
                    break 'search;
                }
                let e = edge as usize;
                let flags = net.edge_flags[e];
                let is_link = flags & LINK != 0;
                if link && is_link {
                    continue;
                }
                // Zero is a valid lower bound on an unpriced station
                // edge. Real distance and access calls charge at least one.
                let Some(expense) = cost(e) else { continue };
                debug_assert!(expense >= 0);
                let dist = d.saturating_add(expense);
                if dist > radius {
                    continue;
                }
                let u = if REVERSE {
                    net.edge_from(e)
                } else {
                    net.edge_to(e)
                };
                let value = D::Value::encode(dist);
                let best = &mut self.best[u];
                if value >= best[is_link as usize] || value >= best[0] {
                    continue;
                }
                if *best == [D::Value::UNREACHED; 2] {
                    reached(u as u32);
                }
                best[is_link as usize] = value;
                self.heap.push(dist, edge);
            }
            if let Some(seed) = pending.next() {
                state = Some(seed);
                continue;
            }
            while let Some((dist, edge)) = self.heap.pop() {
                let e = edge as usize;
                let u = if REVERSE {
                    net.edge_from(e)
                } else {
                    net.edge_to(e)
                };
                let is_link = net.edge_flags[e] & LINK != 0;
                let best = self.best[u];
                let value = D::Value::encode(dist);
                if value == best[is_link as usize] && (!is_link || value < best[0]) {
                    state = Some((u, dist, is_link));
                    break;
                }
            }
        }
        self.heap.clear();
    }
}

#[inline]
fn pedestrian(net: &StreetNetwork, edge: usize) -> bool {
    net.edge_flags[edge] & ALLOWS_PEDESTRIAN != 0
}

/// Access needs only selected stop vertices and destination endpoints.
/// The directory tracks the blocks to reset, so the search never needs a
/// list of visited vertices or a station queue.
#[derive(Default)]
pub(crate) struct PointAccess {
    storage: Option<Storage>,
}

enum Storage {
    Compact(Frontier<Pages<u16>, Seconds>),
    Full(Box<Frontier<Pages>>),
}

impl PointAccess {
    #[cfg(test)]
    pub(super) fn compact(&self) -> bool {
        matches!(self.storage, Some(Storage::Compact(_)))
    }

    pub(crate) fn distance(&self, v: u32) -> i32 {
        match &self.storage {
            Some(Storage::Compact(walk)) => walk.distance(v),
            Some(Storage::Full(walk)) => walk.distance(v),
            None => i32::MAX,
        }
    }

    /// The horizon is exclusive. Both initial edge arrivals, including
    /// their connector state, remain valid even outside that horizon.
    pub(crate) fn start(
        &mut self,
        net: &StreetNetwork,
        origin: &Split,
        limits: &AccessLimits,
    ) -> Result<(), crate::RouteError> {
        limits.cancel.check()?;
        let speed = limits.speed_mps;
        let mms = (speed * 1000.0f32) as i32;
        let starts = split_starts(net, origin, mms, |_| speed);
        self.settle(net, starts, limits, |e| {
            pedestrian(net, e).then(|| walk_edge_seconds(net, e, speed))
        })
    }

    /// Cycling can ride or push on each directed edge. Its partial
    /// start edges need the same directional choice as the full search.
    pub(in crate::street) fn cycle(
        &mut self,
        net: &StreetNetwork,
        graph: &ModeGraph,
        origin: &Split,
        limits: &AccessLimits,
    ) -> Result<(), crate::RouteError> {
        limits.cancel.check()?;
        let starts = start_states(net, graph, origin);
        self.settle(net, starts, limits, |e| graph.bicycle_seconds(net, e))
    }

    fn settle(
        &mut self,
        net: &StreetNetwork,
        starts: [(usize, i32); 2],
        limits: &AccessLimits,
        cost: impl Fn(usize) -> Option<i32>,
    ) -> Result<(), crate::RouteError> {
        let limit = limits.seconds;
        let marker = i32::from(u16::MAX);
        let compact = limit <= marker && starts.iter().all(|&(_, t)| (0..marker).contains(&t));
        // Widen once if needed. Subsequent origins reuse that allocation.
        if !compact && !matches!(self.storage, Some(Storage::Full(_))) {
            self.storage = Some(Storage::Full(Box::new(Frontier::new(net))));
        }
        let storage = self
            .storage
            .get_or_insert_with(|| Storage::Compact(Frontier::new(net)));
        match storage {
            Storage::Compact(walk) => walk.search(net, starts, limits, cost),
            Storage::Full(walk) => walk.search(net, starts, limits, cost),
        }

        // A cancelled walk may have only partly settled the queue.
        limits.cancel.check()
    }

    /// Keep 64-bit totals until the caller chooses how to round them.
    pub(crate) fn time(&self, origin: &Split, dest: &Split, walk_mms: i32) -> Option<i64> {
        walk_to_point(origin, dest, walk_mms, |v| self.distance(v))
    }

    pub(crate) fn access(
        &mut self,
        net: &StreetNetwork,
        origin: &Split,
        destinations: &[Option<Split>],
        limits: &AccessLimits,
        direct: &mut Vec<i32>,
    ) -> Result<(), crate::RouteError> {
        self.start(net, origin, limits)?;
        let mms = (limits.speed_mps * 1000.0f32) as i32;
        direct.clear();
        direct.reserve(destinations.len());
        for group in destinations.chunks(CHECK_INTERVAL) {
            limits.cancel.check()?;
            direct.extend(group.iter().map(|d| {
                d.as_ref()
                    .and_then(|dest| self.time(origin, dest, mms))
                    .map_or(i32::MAX, |t| t.min(i64::from(i32::MAX - 1)) as i32)
            }));
        }
        limits.cancel.check()
    }
}

impl<W: Label, Q: Pending> Frontier<Pages<W>, Q> {
    fn search(
        &mut self,
        net: &StreetNetwork,
        starts: [(usize, i32); 2],
        limits: &AccessLimits,
        cost: impl Fn(usize) -> Option<i32>,
    ) {
        self.best.reset(&[]);
        let starts = starts.map(|(e, t)| {
            let u = net.edge_to(e);
            let link = net.edge_flags[e] & LINK != 0;
            let best = &mut self.best[u][usize::from(link)];
            *best = (*best).min(W::encode(t));
            (u, t, link)
        });
        self.expand::<false>(
            net,
            starts.into_iter(),
            limits.seconds - 1,
            |e| cost(e).map(|t| t.max(1)),
            |_| {},
            || limits.cancel.is_cancelled(),
        );
    }
}
