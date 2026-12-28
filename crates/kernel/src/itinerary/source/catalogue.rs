//! Borrow graph records without building geometry or expanding headways.
use super::Platform;
use crate::transit::bitset::BitSet;
use crate::transit::{layer::Pattern, matrix::weekday, raptor::route_type_mode};
use crate::{CancelToken, RouteError, TransitLayer, TransitMode};

/// The optional date is a GTFS service date. A line with no retained
/// trip on that date does not contribute stops or route records.
pub struct Catalogue<'a> {
    layer: &'a TransitLayer,
    active: Option<BitSet>,
}

/// One nonempty pattern of a line. Several patterns can share a route.
/// Each frequency template counts once, irrespective of its periods.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct CataloguePattern<'a> {
    /// Graph namespace of the source GTFS feed.
    pub feed: &'a str,
    /// Feed-local route_id, including any literal colons.
    pub route: &'a str,
    /// Agency responsible for the line when known.
    pub agency_id: Option<&'a str>,
    /// Published operator name, if present.
    pub agency_name: Option<&'a str>,
    /// Passenger-facing route_short_name.
    pub short_name: Option<&'a str>,
    /// Passenger-facing route_long_name.
    pub long_name: Option<&'a str>,
    /// Original GTFS route_type before mode grouping.
    pub route_type: i32,
    /// None for a route type without a routable transit mode.
    pub mode: Option<TransitMode>,
    /// Scheduled vehicles on the selected service date, or in the full pattern.
    pub scheduled_trips: usize,
    /// Frequency templates, including exact headways, counted once each.
    pub frequency_templates: usize,
    /// One feed-local trip ID from this pattern, in graph order.
    pub example_trip: &'a str,
}

impl TransitLayer {
    /// Resolve service calendars once, before scanning patterns.
    pub fn catalogue(
        &self,
        date: Option<u32>,
        cancel: &CancelToken,
    ) -> Result<Catalogue<'_>, RouteError> {
        cancel.check()?;
        let active = if let Some(date) = date {
            crate::validate_date(date)?;
            let wd = weekday(date);
            let mut active = BitSet::new(self.n_services());
            for (i, s) in self.services.iter().enumerate() {
                if i.is_multiple_of(256) {
                    cancel.check()?
                }
                if s.active_on(date, wd) {
                    active.set(i)
                }
            }
            Some(active)
        } else {
            None
        };
        Ok(Catalogue {
            layer: self,
            active,
        })
    }
}

impl Platform<'_> {
    /// Longitude and latitude of the stop itself. Never substitute a
    /// parent's index anchor for a missing indoor position.
    pub fn point(&self) -> Option<[f64; 2]> {
        let i = self.index;
        let point = [self.layer.stop_lon[i], self.layer.stop_lat[i]];
        (self.layer.has_stop_position(i) && point.iter().all(|v| v.is_finite())).then_some(point)
    }

    /// Whether a street vertex exists. No path to a particular origin is implied.
    pub fn linked(&self) -> bool {
        self.layer.stop_vertex[self.index] >= 0
    }

    /// Whether GTFS pathways describe the station containing this stop.
    pub fn mapped_station(&self) -> bool {
        self.layer.mapped_station(self.index)
    }
}

fn serves(p: &Pattern, i: usize) -> bool {
    i > 0 && p.dropoffs[i] || i + 1 < p.stops.len() && p.pickups[i]
}

impl<'a> Catalogue<'a> {
    fn running(&self, service: u32) -> bool {
        self.active.as_ref().is_none_or(|a| a.get(service as usize))
    }

    /// Without a date or route this visits all stops.txt locations.
    /// Otherwise require a permitted pickup or drop-off on a matching
    /// pattern, including later visits on a loop. A conditional call
    /// counts as service. No accessibility or reachability is implied.
    pub fn visit_stops(
        &self,
        route: Option<(&str, &str)>,
        cancel: &CancelToken,
        mut visit: impl FnMut(Platform<'a>),
    ) -> Result<(), RouteError> {
        cancel.check()?;
        let layer = self.layer;
        if self.active.is_some() || route.is_some() {
            let mut selected = BitSet::new(layer.n_stops());
            for p in &layer.patterns {
                cancel.check()?;
                if route.is_some() && layer.route_key(p) != route {
                    continue;
                }
                if !p.services.iter().any(|&s| self.running(s)) {
                    continue;
                }
                for (i, &stop) in p.stops.iter().enumerate() {
                    if i.is_multiple_of(256) {
                        cancel.check()?
                    }
                    if serves(p, i) {
                        selected.set(stop as usize)
                    }
                }
            }
            for index in selected.ones() {
                cancel.check()?;
                visit(Platform { layer, index });
            }
        } else {
            for index in 0..layer.n_stops() {
                if index.is_multiple_of(256) {
                    cancel.check()?
                }
                visit(Platform { layer, index });
            }
        }
        cancel.check()
    }

    /// Visit route patterns in graph order. A stop filter matches actual
    /// boarding or alighting positions and counts a looping pattern once.
    pub fn visit_routes(
        &self,
        stop: Option<(&str, &str)>,
        cancel: &CancelToken,
        mut visit: impl FnMut(CataloguePattern<'a>),
    ) -> Result<(), RouteError> {
        cancel.check()?;
        let layer = self.layer;
        let at = if let Some((feed, id)) = stop {
            let Some(s) = layer.platform(feed, id) else {
                return cancel.check();
            };
            Some(s.index as u32)
        } else {
            None
        };
        let mut pattern = |index: usize| -> Result<(), RouteError> {
            cancel.check()?;
            let p = &layer.patterns[index];
            if let Some(s) = at {
                if !p
                    .stops
                    .iter()
                    .enumerate()
                    .any(|(i, &t)| s == t && serves(p, i))
                {
                    return Ok(());
                }
            }
            let Some((feed, route)) = layer.route_key(p) else {
                return Ok(());
            };
            let mut example = None;
            let (mut scheduled_trips, mut frequency_templates) = (0, 0);
            for (i, trip) in p.trips.iter().enumerate() {
                if i.is_multiple_of(256) {
                    cancel.check()?
                }
                if !self.running(trip.service) {
                    continue;
                }
                example.get_or_insert(trip.trip_id.as_ref());
                if trip.is_frequency() {
                    frequency_templates += 1
                } else {
                    scheduled_trips += 1
                }
            }
            let Some(example_trip) = example else {
                return Ok(());
            };
            let r = &layer.routes[layer.pattern_route[index] as usize];
            visit(CataloguePattern {
                feed,
                route,
                agency_id: r.agency_id.as_deref(),
                agency_name: r.agency_name.as_deref(),
                short_name: r.short_name.as_deref(),
                long_name: r.long_name.as_deref(),
                route_type: p.route_type,
                mode: route_type_mode(p.route_type).flatten(),
                scheduled_trips,
                frequency_templates,
                example_trip,
            });
            Ok(())
        };
        if let Some(i) = at {
            for &p in &layer.patterns_for_stop[i as usize] {
                pattern(p as usize)?
            }
        } else {
            for p in 0..layer.n_patterns() {
                pattern(p)?
            }
        }
        cancel.check()
    }
}
