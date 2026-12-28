// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Share directional street searches across planning and stop inspection.

mod cache;
mod entrances;
pub(super) use cache::Walks;
pub(super) use entrances::Endpoint;

use super::{
    search, ItineraryParams, Mode, Planner, Point, RouteError, Router, Split, StopLeg,
    StreetNetwork, TransitLayer, ViaOrders,
};
use crate::itinerary::transit::{stop_index, valid_egress};
use crate::street::{link::find_split, stops::StopIndex};

#[derive(Clone, Copy)]
pub(super) struct StopPaths<'a, 's> {
    net: &'a StreetNetwork,
    layer: &'a TransitLayer,
    p: &'a ItineraryParams,
    stops: &'a StopIndex,
    station: &'s [i32],
    walks: Option<&'s Walks>,
}

impl<'a, 's> StopPaths<'a, 's> {
    pub(super) fn from_planner(
        planner: &'a Planner<'a>,
        sn: &'s search::Network<'_>,
        walks: Option<&'s Walks>,
    ) -> Self {
        Self {
            net: planner.net,
            layer: planner.layer,
            p: planner.p,
            stops: &planner.vertex_stop,
            station: &sn.station,
            walks,
        }
    }

    pub(super) fn access(
        self,
        o: Point,
        scratch: &mut Vec<u32>,
        via: &mut ViaOrders,
    ) -> (Endpoint<'a>, Vec<StopLeg>) {
        let (net, p) = (self.net, self.p);
        let mut access = Router::new(net, p.mode, p.req(), false);
        access.stop_search(self.stops);
        access.time_limit = p.stop_search_limit(p.mode);
        let access_split = find_split(net, o.0, o.1, p.mode, scratch);
        if let Some(legs) = self.restore(access_split, &mut access) {
            return self.finish(o, access, legs);
        }
        via.prepare(&mut access);
        if let Some(os) = access_split {
            access.set_origin_split(os);
            access.route(&p.cancel);
        }
        via.collect(&mut access);
        let mut access_legs: Vec<StopLeg> = Vec::new();
        if access_split.is_some() {
            for &s in &access.stops_order {
                let secs = access.reached_stops()[&s];
                access_legs.push(StopLeg {
                    stop: s,
                    secs,
                    walk: if p.mode == Mode::Walk { secs } else { 0 },
                });
            }
        }
        access_legs.sort_unstable_by_key(|l| l.stop);

        self.remember(&access, &access_legs);
        self.finish(o, access, access_legs)
    }

    pub(super) fn egress(
        self,
        d: Point,
        scratch: &mut Vec<u32>,
        via: &mut ViaOrders,
    ) -> Result<(Endpoint<'a>, Option<Split>, Vec<StopLeg>), RouteError> {
        let (net, p, layer) = (self.net, self.p, self.layer);
        let mut egress = Router::new(net, p.egress_mode, p.req(), true);
        egress.stop_search(self.stops);
        egress.time_limit = p.stop_search_limit(p.egress_mode);
        let egress_split = find_split(net, d.0, d.1, p.egress_mode, scratch);
        if let Some(legs) = self.restore(egress_split, &mut egress) {
            let (egress, legs) = self.finish(d, egress, legs);
            return Ok((egress, egress_split, legs));
        }
        via.prepare(&mut egress);
        let mut egress_ok = false;
        if let Some(ds) = egress_split {
            if egress.set_egress_origin(ds) {
                egress.route(&p.cancel);
                via.collect(&mut egress);
                egress_ok = true;
                if let Some(why) = egress.unsupported {
                    return Err(RouteError::Invalid(format!("not supported: {why}")));
                }
            }
        }
        let mut egress_legs: Vec<StopLeg> = Vec::new();
        if let (true, Some(ds)) = (egress_ok, egress_split) {
            let mut stops: Vec<u32> = egress.stops_order.clone();
            stops.sort_unstable();
            for s in stops {
                let v = layer.stop_vertex[s as usize];
                let drawable = v >= 0
                    && egress
                        .state_at_vertex(v as u32)
                        .is_some_and(|st| valid_egress(&egress, st, &ds));
                if !drawable {
                    continue;
                }
                let secs = egress.reached_stops()[&s];
                egress_legs.push(StopLeg {
                    stop: s,
                    secs,
                    walk: if p.egress_mode == Mode::Walk { secs } else { 0 },
                });
            }
        }

        self.remember(&egress, &egress_legs);
        let (egress, egress_legs) = self.finish(d, egress, egress_legs);
        Ok((egress, egress_split, egress_legs))
    }

    fn station_times(self, legs: &mut Vec<StopLeg>, mode: Mode) {
        if !self.station.is_empty() {
            legs.retain_mut(|leg| {
                if mode == Mode::Walk {
                    leg.secs = leg.secs.saturating_add(self.station[leg.stop as usize]);
                    leg.walk = leg.secs;
                }
                leg.secs <= self.p.max_time_s(mode)
            });
        }
    }
}

/// A directional walk to or from a stop, independent of the service calendar.
#[derive(Clone, Debug)]
pub struct StopWalkParams {
    /// False for travel to the stop, true for travel from the stop.
    pub reverse: bool,
    /// Inclusive limit for the entire walk, including any station allowance.
    pub walk_minutes: u32,
    /// Walking speed in km/h.
    pub walk_kmh: f64,
    /// Use the same turn and signal costs as detailed routing.
    pub walk_intersections: bool,
    /// Time multiplier for fixed OSM stairs in either direction, 1..=10.
    pub stairs_time_factor: f64,
    /// Time model for GTFS station pathways.
    pub pathway_timing: crate::PathwayTiming,
    /// Also consider walking directly on mapped pathways at exact GTFS entrance coordinates.
    pub exact_entrances: bool,
    /// Extra connection time at dedicated subway stops without pathways.
    pub subway_access_s: u16,
    /// Waive subway allowances for unambiguous OSM references.
    pub osm_boarding_links: bool,
    /// Cap the sorted response at 1..=4096 stops, after searching.
    pub max_results: usize,
    /// Stop signal for this street search.
    pub cancel: crate::CancelToken,
}

impl Default for StopWalkParams {
    fn default() -> Self {
        Self {
            reverse: false,
            walk_minutes: 20,
            walk_kmh: 3.6,
            walk_intersections: false,
            stairs_time_factor: 1.0,
            pathway_timing: Default::default(),
            exact_entrances: false,
            subway_access_s: 0,
            osm_boarding_links: false,
            max_results: 100,
            cancel: crate::CancelToken::default(),
        }
    }
}

/// A stop on at least one route pattern. Service, pickup and drop-off
/// permissions depend on the vehicle and date, beyond this street search.
#[derive(Clone, Debug)]
pub struct StopWalk<'a> {
    /// Scoped GTFS stop ID.
    pub id: &'a str,
    /// Published stop name, if present.
    pub name: Option<&'a str>,
    /// GTFS latitude in degrees.
    pub latitude: f64,
    /// GTFS longitude in degrees.
    pub longitude: f64,
    /// Total walking time, rounded to integer seconds as in a journey.
    pub seconds: u32,
    /// Dedicated subway allowance included in the total.
    pub allowance_s: u32,
    /// Station has explicit pathways. A given walk may use none of them.
    pub mapped_station: bool,
    /// The chosen walk used a station entrance without a street connector.
    pub at_entrance: bool,
    /// Effective declaration, including inherited values.
    pub wheelchair_boarding: Option<bool>,
}

/// Physical platform reachability before checking the day's service.
#[derive(Clone, Debug)]
pub struct StopWalks<'a> {
    /// Count of all matching stops before the output limit.
    pub matched: usize,
    /// Walks ordered by duration, then scoped stop ID in UTF-8 byte order.
    pub stops: Vec<StopWalk<'a>>,
}

/// Reach transit stops walking from a point or toward it. Takes
/// (latitude, longitude) in degrees. A street-only graph, invalid input or
/// cancellation is an error. An unlinked point gives zero matches.
pub fn stop_walks<'a>(
    graph: &'a crate::Network,
    point: (f64, f64),
    q: &StopWalkParams,
) -> Result<StopWalks<'a>, RouteError> {
    q.cancel.check()?;
    graph.check_stair_time_factor(q.stairs_time_factor)?;
    if !(-90.0..=90.0).contains(&point.0)
        || !(-180.0..=180.0).contains(&point.1)
        || !(1..=240).contains(&q.walk_minutes)
        || !(0.1..=12.0).contains(&q.walk_kmh)
    {
        return Err(RouteError::Invalid(
            "invalid stop walk coordinates, time or speed".into(),
        ));
    }
    if !(1..=4096).contains(&q.max_results) {
        return Err(RouteError::Invalid(
            "expected max_results in 1..4096".into(),
        ));
    }
    let layer = graph
        .transit()
        .ok_or_else(|| RouteError::Invalid("stop access requires a transit network".into()))?;
    let p = ItineraryParams {
        max_walk_time: q.walk_minutes as i32,
        walk_speed: q.walk_kmh,
        walk_intersections: q.walk_intersections,
        stairs_time_factor: q.stairs_time_factor,
        pathway_timing: q.pathway_timing,
        exact_entrances: q.exact_entrances,
        cancel: q.cancel.clone(),
        ..ItineraryParams::default()
    };
    let costs = search::station_costs(
        layer,
        crate::TimingPolicy {
            subway_access_s: q.subway_access_s,
            osm_boarding_links: q.osm_boarding_links,
            ..crate::TimingPolicy::default()
        },
    );
    let vertices = stop_index(layer);
    let paths = StopPaths {
        net: graph.street(),
        layer,
        p: &p,
        stops: &vertices,
        station: &costs,
        walks: Some(&graph.option_cache.walks),
    };
    let mut via = ViaOrders::as_stated();
    let mut scratch = Vec::new();
    let (endpoint, mut legs) = if q.reverse {
        let (walk, _, legs) = paths.egress(point, &mut scratch, &mut via)?;
        (walk, legs)
    } else {
        paths.access(point, &mut scratch, &mut via)
    };
    q.cancel.check()?;
    // Keep only small StopLeg values through selection. Do not copy
    // names or build metadata for potentially thousands of discarded stops.
    legs.retain(|leg| !layer.patterns_for_stop[leg.stop as usize].is_empty());
    let matched = legs.len();
    let order = |a: &StopLeg, b: &StopLeg| {
        a.secs
            .cmp(&b.secs)
            .then_with(|| layer.stop_ids[a.stop as usize].cmp(&layer.stop_ids[b.stop as usize]))
    };
    if matched > q.max_results {
        legs.select_nth_unstable_by(q.max_results, order);
        legs.truncate(q.max_results);
    }
    legs.sort_unstable_by(order);
    let mut stops = Vec::with_capacity(legs.len());
    for leg in legs {
        let s = leg.stop as usize;
        stops.push(StopWalk {
            id: &layer.stop_ids[s],
            name: layer.stop_names.get(s).and_then(|v| v.as_deref()),
            latitude: layer.stop_lat[s],
            longitude: layer.stop_lon[s],
            seconds: u32::try_from(leg.secs)
                .map_err(|_| RouteError::Invalid("invalid stop walk clock".into()))?,
            allowance_s: costs.get(s).copied().unwrap_or(0) as u32,
            mapped_station: layer.mapped_station(s),
            at_entrance: endpoint.at_entrance(leg.stop),
            wheelchair_boarding: layer.wheelchair_boarding(s),
        });
    }
    q.cancel.check()?;
    Ok(StopWalks { matched, stops })
}
