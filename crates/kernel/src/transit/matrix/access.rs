// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Route one origin to stops and destination splits. Both matrix views
//! retain the same per-worker buffers and propagate cancellation separately
//! from an origin that could not be linked.

use super::{walk, TransitLayer, TransitParams};
use crate::street::{
    link::{find_split, Split},
    router::{access_search_from, Mode, ModeGraph, Search},
    StreetNetwork,
};
use crate::RouteError;

/// The street search uses the requested mode, then continues on foot
/// after a bicycle or car. Walk-only queries need no mode graph.
pub(in crate::transit) struct Access {
    vehicle: Option<(ModeGraph, ModeGraph)>,
    limits: walk::AccessLimits,
}

/// Surface queries can free these buffers before grid propagation.
#[derive(Default)]
pub(in crate::transit) struct AccessScratch {
    split: Vec<u32>,
    walk: walk::PointAccess,
    vehicle: Option<Search>,
}

/// Valid after a successful search from a linked origin.
#[derive(Default)]
pub(in crate::transit) struct AccessTimes {
    /// Seconds to each destination, in input order. Missing costs use MAX.
    pub(in crate::transit) direct: Vec<i32>,
    /// Linked, reachable stops and seconds in ascending stop order.
    pub(in crate::transit) stops: Vec<(u32, i32)>,
}

impl Access {
    pub(in crate::transit) fn new(net: &StreetNetwork, p: &TransitParams) -> Self {
        let graph = |mode| ModeGraph::with_speeds(net, mode, p.walk_speed, p.bike_speed, p.max_lts);
        let mode_limit = match p.mode {
            Mode::Walk => p.max_walk_time,
            Mode::Bicycle => p.max_bike_time,
            Mode::Car => p.max_car_time,
        };
        Self {
            vehicle: (p.mode != Mode::Walk).then(|| (graph(p.mode), graph(Mode::Walk))),
            limits: walk::AccessLimits {
                speed_mps: (p.walk_speed * 5.0 / 18.0) as f32,
                seconds: p.max_trip_duration.min(mode_limit) * 60,
                cancel: p.cancel.clone(),
            },
        }
    }

    pub(in crate::transit) fn mode(&self) -> Mode {
        self.vehicle
            .as_ref()
            .map_or(Mode::Walk, |(graph, _)| graph.mode())
    }

    /// False means the origin could not be linked. A cancelled call
    /// leaves scratch data that must not be published or memoized.
    pub(in crate::transit) fn search(
        &self,
        net: &StreetNetwork,
        layer: &TransitLayer,
        (lat, lon): (f64, f64),
        destinations: &[Option<Split>],
        search: &mut AccessScratch,
        times: &mut AccessTimes,
    ) -> Result<bool, RouteError> {
        self.limits.cancel.check()?;
        let Some(origin) = find_split(net, lat, lon, self.mode(), &mut search.split) else {
            self.limits.cancel.check()?;
            return Ok(false);
        };
        let AccessTimes { direct, stops } = times;
        stops.clear();
        if let Some((graph, foot)) = &self.vehicle {
            let vehicle = search.vehicle.get_or_insert_with(|| Search::new(net));
            access_search_from(
                net,
                graph,
                Some(foot),
                &origin,
                destinations,
                self.limits.seconds,
                vehicle,
                direct,
            );
            let vertex_time = vehicle.vertex_time();
            self.collect(layer, stops, |v| vertex_time[v as usize])?;
        } else {
            search
                .walk
                .access(net, &origin, destinations, &self.limits, direct)?;
            self.collect(layer, stops, |v| search.walk.distance(v))?;
        }
        self.limits.cancel.check()?;
        Ok(true)
    }

    fn collect(
        &self,
        layer: &TransitLayer,
        stops: &mut Vec<(u32, i32)>,
        time: impl Fn(u32) -> i32,
    ) -> Result<(), RouteError> {
        for (page, vertices) in layer.stop_vertex.chunks(walk::CHECK_INTERVAL).enumerate() {
            self.limits.cancel.check()?;
            let first = page * walk::CHECK_INTERVAL;
            stops.extend(vertices.iter().enumerate().filter_map(|(i, &v)| {
                let t = time(u32::try_from(v).ok()?);
                (t < self.limits.seconds).then_some(((first + i) as u32, t))
            }));
        }
        Ok(())
    }
}
