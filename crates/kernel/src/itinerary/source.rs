//! Borrow passenger information from the exact selected vehicle.
//! The boarding and alighting positions disambiguate loops in a pattern.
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
        }
    }

    /// The feed supplied this clock without qualifications.
    pub fn published(self) -> bool {
        !(self.missing || self.approximate || self.conditional || self.scenario)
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
        if self.trip_id != trip.trip_id
            || self.board_stop_id != layer.stop_ids[board]
            || self.alight_stop_id != layer.stop_ids[alight]
        {
            return None;
        }
        let route = layer.routes.get(*layer.pattern_route.get(p)? as usize)?;
        Some(RideSource {
            route_type: pat.route_type,
            short_name: route.short_name.as_deref(),
            long_name: route.long_name.as_deref(),
            board_name: layer.stop_names[board].as_deref(),
            alight_name: layer.stop_names[alight].as_deref(),
            shape: layer.pattern_shape.get(p).is_some_and(Option::is_some),
            service_id: layer.service_ids.get(trip.service as usize)?,
            headsign: trip.headsign.as_deref(),
            board: EventSource::new(trip, i, true),
            alight: EventSource::new(trip, j, false),
        })
    }
}
