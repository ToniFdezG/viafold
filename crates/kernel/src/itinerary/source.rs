//! Borrow passenger information from the exact selected vehicle.
//! The boarding and alighting positions disambiguate loops in a pattern.
mod catalogue;
pub use catalogue::{Catalogue, CataloguePattern};

use super::ItineraryLeg;
use crate::transit::layer::TripSchedule;
use crate::TransitLayer;

/// Evidence in a GTFS call before interpolation or scenario changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventSource {
    /// The requested clock was absent. The opposite clock might be present.
    pub missing: bool,
    /// Neither arrival nor departure was given.
    pub interpolated: bool,
    /// The source specified a non-exact timepoint.
    pub approximate: bool,
    /// The relevant boarding or alighting needs special arrangements.
    pub conditional: bool,
    /// The timetable came from a simulation.
    pub scenario: bool,
    /// A time predicted in a dated update, including propagated delays.
    pub realtime: bool,
}

impl EventSource {
    fn new(trip: &TripSchedule, pos: usize, departure: bool) -> Self {
        let v = trip.flags(pos);
        Self {
            missing: v & if departure { 2 } else { 1 } != 0,
            interpolated: v & 3 == 3,
            approximate: v & 4 != 0,
            conditional: v & if departure { 8 } else { 16 } != 0,
            scenario: v & 32 != 0,
            realtime: v & if departure { 128 } else { 64 } != 0,
        }
    }

    /// The feed supplied this clock without qualifications.
    pub fn published(self) -> bool {
        !(self.missing || self.approximate || self.conditional || self.scenario || self.realtime)
    }
}

/// Public labels and event provenance in the graph used to plan a ride.
#[derive(Clone, Debug)]
pub struct RideSource<'a> {
    /// GTFS route type before conversion to a mode.
    pub route_type: i32,
    /// Short route label.
    pub short_name: Option<&'a str>,
    /// Full route label.
    pub long_name: Option<&'a str>,
    /// GTFS departure stop name.
    pub board_name: Option<&'a str>,
    /// GTFS arrival stop name.
    pub alight_name: Option<&'a str>,
    /// Whether the pattern has a GTFS shape rather than a stop line.
    pub shape: bool,
    /// Published vehicle and stop declarations. Missing data stays unknown.
    pub wheelchair_accessible: Option<bool>,
    /// Effective declaration at the boarding platform.
    pub wheelchair_boarding: Option<bool>,
    /// Effective declaration at the alighting platform.
    pub wheelchair_alighting: Option<bool>,
    /// GTFS service key within the trip's feed.
    pub service_id: &'a str,
    /// GTFS trip headsign, without stop-specific overrides.
    pub headsign: Option<&'a str>,
    /// Source status of the departure.
    pub board: EventSource,
    /// Source status of the arrival.
    pub alight: EventSource,
}

impl ItineraryLeg {
    /// Read the actual search result on its original transit layer.
    /// No match by wall clock or trip name is used. Returns None on a
    /// street leg, unknown trip, or inconsistent graph.
    pub fn source<'a>(&self, layer: &'a TransitLayer) -> Option<RideSource<'a>> {
        let p = self.pattern? as usize;
        let pat = layer.patterns.get(p)?;
        let trip = pat.trips.get(self.selected_trip?)?;
        let i = self.board_stop_sequence?.checked_sub(1)? as usize;
        let j = self.alight_stop_sequence?.checked_sub(1)? as usize;
        let board = *pat.stops.get(i)? as usize;
        let alight = *pat.stops.get(j)? as usize;
        if self.trip_id != trip.trip_id.as_ref()
            || self.board_stop_id != layer.stop_ids[board]
            || self.alight_stop_id != layer.stop_ids[alight]
        {
            return None;
        }
        let route = layer.routes.get(*layer.pattern_route.get(p)? as usize)?;
        Some(RideSource {
            route_type: pat.route_type,
            wheelchair_accessible: wheelchair(trip),
            wheelchair_boarding: layer.wheelchair_boarding(board),
            wheelchair_alighting: layer.wheelchair_boarding(alight),
            short_name: route.short_name.as_deref(),
            long_name: route.long_name.as_deref(),
            board_name: layer.stop_names[board].as_deref(),
            alight_name: layer.stop_names[alight].as_deref(),
            shape: layer.pattern_shape.get(p).is_some_and(Option::is_some),
            service_id: layer.service_ids.get(trip.service as usize)?,
            headsign: layer.headsign(trip),
            board: EventSource::new(trip, i, true),
            alight: EventSource::new(trip, j, false),
        })
    }
}

fn wheelchair(trip: &TripSchedule) -> Option<bool> {
    match trip.wheelchair {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// A read-only view over a vehicle and its original pattern.
pub struct Vehicle<'a> {
    pattern_id: usize,
    layer: &'a TransitLayer,
    pattern: &'a crate::transit::layer::Pattern,
    trip: &'a TripSchedule,
}

/// One scheduled stop or frequency-template offset. Stop IDs include
/// the feed before the first colon. Preserve the order, including loops.
pub struct Call<'a> {
    /// Original stop_sequence, or one-based position for synthetic lines.
    pub stop_sequence: u32,
    /// Effective stop accessibility inherited from its station if needed.
    pub wheelchair_boarding: Option<bool>,
    /// Feed and stop key.
    pub stop: &'a str,
    /// Matching OSM metro node, where unambiguous. No path is implied.
    pub metro_node: Option<i64>,
    /// Optional GTFS name.
    pub name: Option<&'a str>,
    /// Seconds since midnight or relative to the template's first departure.
    pub arrival_s: i32,
    /// Same clock as arrival.
    pub departure_s: i32,
    /// Passenger pickup is not prohibited.
    pub pickup: bool,
    /// Passenger drop-off is not prohibited.
    pub drop_off: bool,
    /// Arrival evidence.
    pub alight: EventSource,
    /// Departure evidence.
    pub board: EventSource,
}

impl TransitLayer {
    /// Resolve a vehicle by its pattern and schedule indices on this
    /// exact snapshot. Used with [JourneyRide](crate::JourneyRide) to
    /// avoid matching departures by time or scanning other schedules.
    /// No calendar filter is applied. Unknown indices return `None`.
    pub fn vehicle_at(&self, pattern: u32, trip: u32) -> Option<Vehicle<'_>> {
        let pattern_id = pattern as usize;
        let pattern = self.patterns.get(pattern_id)?;
        Some(Vehicle {
            pattern_id,
            layer: self,
            pattern,
            trip: pattern.trips.get(trip as usize)?,
        })
    }

    /// Look up a running trip on a service day. No additional city-sized
    /// string index is kept for occasional diagnostic lookups.
    pub fn vehicle(
        &self,
        feed: &str,
        id: &str,
        date: u32,
    ) -> Result<Option<Vehicle<'_>>, crate::RouteError> {
        crate::validate_date(date)?;
        let wd = crate::transit::matrix::weekday(date);
        for (pattern_id, pattern) in self.patterns.iter().enumerate() {
            let Some(&stop) = pattern.stops.first() else {
                continue;
            };
            if self.stop_ids[stop as usize].split_once(':').map(|x| x.0) != Some(feed) {
                continue;
            }
            if let Some(trip) = pattern.trips.iter().find(|t| {
                t.trip_id.as_ref() == id && self.services[t.service as usize].active_on(date, wd)
            }) {
                return Ok(Some(Vehicle {
                    pattern_id,
                    layer: self,
                    pattern,
                    trip,
                }));
            }
        }
        Ok(None)
    }
}

impl<'a> Vehicle<'a> {
    /// The direction from trips.txt. Missing directions remain distinct.
    pub fn direction(&self) -> Option<u8> {
        self.trip.direction_id
    }

    /// One call by zero-based position. Returns `None` outside the
    /// pattern. The source stop sequence can be sparse or start at zero.
    pub fn call(&self, position: u32, equal_stops: bool) -> Option<Call<'a>> {
        let i = position as usize;
        (i < self.pattern.stops.len()).then(|| self.call_at(i, equal_stops))
    }

    /// Vehicle accessibility as supplied in trips.txt.
    pub fn wheelchair_accessible(&self) -> Option<bool> {
        wheelchair(self.trip)
    }
    /// GTFS route key in the trip's feed.
    pub fn route(&self) -> &'a str {
        &self.pattern.route_id
    }
    /// Service calendar key in the trip's feed.
    pub fn service(&self) -> &'a str {
        &self.layer.service_ids[self.trip.service as usize]
    }
    /// Published passenger destination.
    pub fn headsign(&self) -> Option<&'a str> {
        self.layer.headsign(self.trip)
    }

    /// Periods as (start, end, headway, exact) in seconds. Empty for
    /// scheduled service. No random departure is invented.
    pub fn frequencies(&self) -> impl Iterator<Item = (i32, i32, i32, bool)> + '_ {
        self.trip
            .frequencies
            .iter()
            .map(|f| (f.start, f.end, f.headway, f.exact))
    }

    /// The two interpolation models use identical evidence flags.
    pub fn calls(&self, equal_stops: bool) -> impl Iterator<Item = Call<'a>> + '_ {
        (0..self.pattern.stops.len()).map(move |i| self.call_at(i, equal_stops))
    }

    /// Feed-local vehicle key. For frequency service this names the template.
    pub fn id(&self) -> &'a str {
        &self.trip.trip_id
    }

    /// Short and long names from routes.txt, where present.
    pub fn route_names(&self) -> (Option<&'a str>, Option<&'a str>) {
        let Some(route) = self
            .layer
            .pattern_route
            .get(self.pattern_id)
            .and_then(|&id| self.layer.routes.get(id as usize))
        else {
            return (None, None);
        };
        (route.short_name.as_deref(), route.long_name.as_deref())
    }

    /// The mode classification used in routing. Air services and
    /// unsupported route types do not belong to a routable transit mode.
    pub fn mode(&self) -> Option<crate::TransitMode> {
        crate::transit::raptor::route_type_mode(self.route_type()).flatten()
    }

    /// Original GTFS route_type for this service.
    pub fn route_type(&self) -> i32 {
        self.pattern.route_type
    }

    fn call_at(&self, i: usize, equal_stops: bool) -> Call<'a> {
        let s = self.pattern.stops[i];
        Call {
            stop_sequence: self.layer.sequence_at(self.trip, i),
            wheelchair_boarding: self.layer.wheelchair_boarding(s as usize),
            stop: &self.layer.stop_ids[s as usize],
            metro_node: (self.layer.metro_ref[s as usize] != 0)
                .then_some(self.layer.metro_ref[s as usize]),
            name: self.layer.stop_names[s as usize].as_deref(),
            arrival_s: self.trip.clock(i, false, equal_stops),
            departure_s: self.trip.clock(i, true, equal_stops),
            pickup: self.pattern.pickups[i],
            drop_off: self.pattern.dropoffs[i],
            alight: EventSource::new(self.trip, i, false),
            board: EventSource::new(self.trip, i, true),
        }
    }
}

/// A GTFS stop on one graph. Only patterns serving this stop are scanned.
/// Positions remain distinct if a trip returns to the same stop.
pub struct Platform<'a> {
    layer: &'a TransitLayer,
    index: usize,
}

impl TransitLayer {
    /// Resolve a feed-local stop key. A local ID may contain colons.
    /// No secondary copy of all stop names or IDs is allocated.
    pub fn platform(&self, feed: &str, stop: &str) -> Option<Platform<'_>> {
        let index = self
            .stop_ids
            .iter()
            .position(|v| v.split_once(':') == Some((feed, stop)))?;
        Some(Platform { layer: self, index })
    }
}

impl<'a> Platform<'a> {
    /// Feed and local stop ID separated by the first colon.
    pub fn id(&self) -> &'a str {
        &self.layer.stop_ids[self.index]
    }

    /// The published stop name, if present.
    pub fn name(&self) -> Option<&'a str> {
        self.layer.stop_names[self.index].as_deref()
    }

    /// Effective declaration, including inherited station values.
    pub fn wheelchair_boarding(&self) -> Option<bool> {
        self.layer.wheelchair_boarding(self.index)
    }

    /// Visit every pickup or drop-off on a service date. A departure
    /// requires a subsequent stop and an arrival a preceding one.
    /// A skipped stop, cancelled vehicle or prohibited call is absent.
    /// Frequency templates are visited once per stop position, with
    /// offsets from the first departure. The caller chooses how to
    /// display their service periods. No chronological order is implied.
    pub fn visit_calls(
        &self,
        date: u32,
        departures: bool,
        equal_stops: bool,
        cancel: &crate::CancelToken,
        mut visit: impl FnMut(Vehicle<'a>, Call<'a>) -> Result<(), crate::RouteError>,
    ) -> Result<(), crate::RouteError> {
        cancel.check()?;
        crate::validate_date(date)?;
        let wd = crate::transit::matrix::weekday(date);
        let layer = self.layer;
        for &idx in &layer.patterns_for_stop[self.index] {
            cancel.check()?;
            let pattern = &layer.patterns[idx as usize];
            for (i, &stop) in pattern.stops.iter().enumerate() {
                if stop as usize != self.index {
                    continue;
                }
                let allowed = if departures {
                    i + 1 < pattern.stops.len() && pattern.pickups[i]
                } else {
                    i > 0 && pattern.dropoffs[i]
                };
                if !allowed {
                    continue;
                }
                for (j, trip) in pattern.trips.iter().enumerate() {
                    if j.is_multiple_of(256) {
                        cancel.check()?;
                    }
                    if layer.services[trip.service as usize].active_on(date, wd) {
                        let vehicle = Vehicle {
                            pattern_id: idx as usize,
                            layer,
                            pattern,
                            trip,
                        };
                        let call = vehicle.call_at(i, equal_stops);
                        visit(vehicle, call)?;
                    }
                }
            }
        }
        cancel.check()
    }
}
