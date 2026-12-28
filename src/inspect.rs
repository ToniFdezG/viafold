//! Public network and timetable diagnostics, without cloning the underlying graph.
use crate::{Engine, Interpolation, model::EventEvidence};
use serde::{Deserialize, Serialize};

/// Counts from one static feed at import, across every service date.
/// A malformed trip is counted once, at its first rejection reason.
/// Unsupported demand-responsive service is outside these counters.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct FeedExclusions<'a> {
    /// Graph namespace. File paths and provider messages are omitted.
    pub feed: &'a str,
    /// Trips without any stop time rows.
    pub no_stop_times: usize,
    /// Trips referring to a missing stop.
    pub unknown_stop: usize,
    /// Trips referring to a missing route.
    pub unknown_route: usize,
    /// Trips with a service ID absent from both calendar tables.
    pub unknown_service: usize,
    /// Trips that cannot be timed at an endpoint.
    pub missing_end_time: usize,
    /// A negative travel or dwell time, including a clock running backwards.
    pub negative_time: usize,
    /// Frequency templates without a retained period.
    pub invalid_frequencies: usize,
}
impl<'a> FeedExclusions<'a> {
    fn new(feed: &'a str, counts: viafold_kernel::DroppedTrips) -> Self {
        Self {
            feed,
            no_stop_times: counts.no_stop_times,
            unknown_stop: counts.unknown_stop,
            unknown_route: counts.unknown_route,
            unknown_service: counts.unknown_service,
            missing_end_time: counts.missing_end_time,
            negative_time: counts.negative_time,
            invalid_frequencies: counts.invalid_frequencies,
        }
    }
}

/// Inventory of one graph. Counts include inactive services.
#[derive(Debug, Serialize)]
pub struct Inventory<'a> {
    pub version: &'static str,
    pub graph_format: u32,
    /// Walking and boarding restrictions chosen at build time.
    pub profile: &'static str,
    /// The graph retains the distinction between fixed steps and other ways.
    pub osm_stairs: bool,
    /// Installed, dated GTFS-Realtime revisions.
    pub snapshots: &'a [crate::SnapshotInfo],
    pub vertices: usize,
    pub directed_edges: usize,
    pub restrictions: usize,
    pub feeds: &'a [String],
    /// Fixed-schedule import exclusions in feed order, before live updates.
    pub dropped_trips: Vec<FeedExclusions<'a>>,
    pub stops: usize,
    pub linked_stops: usize,
    /// Declared connections in pathways.txt, excluding inferred connectors.
    pub pathways: usize,
    /// Declared pathways excluded for lack of usable time or length.
    pub unpriced_pathways: usize,
    /// Boarding area and access connectors inferred from station membership.
    pub station_connectors: usize,
    pub patterns: usize,
    pub services: usize,
    pub frequencies: bool,
    /// Common agency time zone as declared, without civil clock conversion.
    pub agency_timezone: Option<&'a str>,
    /// Stop or vehicle restrictions consulted in detailed routing.
    pub transfer_rules: usize,
    /// Scheduled pairs allowing passengers to continue on board.
    pub through_trips: usize,
    /// Scheduled pairs requiring passengers to leave the vehicle.
    pub required_reboardings: usize,
    /// Pairs involving frequency services of ambiguous vehicle identity.
    pub unsupported_trip_links: u64,
}

/// Inspect one vehicle's dated schedule in the original order of its stops.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimetableRequest {
    pub date: u32,
    pub feed: String,
    pub trip: String,
    #[serde(default)]
    pub interpolation: Interpolation,
}

/// Half-open GTFS frequency period. Seconds are relative to service midnight.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Period {
    pub start_s: i32,
    pub end_s: i32,
    pub headway_s: i32,
    pub exact: bool,
}

/// One stop in pattern order. A stop may recur.
#[derive(Debug, Serialize)]
pub struct Call<'a> {
    pub stop_sequence: u32,
    pub stop: &'a str,
    pub metro_node: Option<i64>,
    pub name: Option<&'a str>,
    pub arrival_s: i32,
    pub departure_s: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wheelchair_boarding: Option<bool>,
    pub pickup: bool,
    pub drop_off: bool,
    pub board: EventEvidence,
    pub alight: EventEvidence,
}

/// A vehicle's scheduled calls. When periods exist the call clocks are
/// offsets from the first departure in the template.
#[derive(Debug, Serialize)]
pub struct Timetable<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wheelchair_accessible: Option<bool>,
    pub route: &'a str,
    pub service: &'a str,
    pub headsign: Option<&'a str>,
    pub clock: &'static str,
    pub periods: Vec<Period>,
    pub calls: Vec<Call<'a>>,
}

impl EventEvidence {
    pub(crate) fn from_source(
        s: viafold_kernel::EventSource,
        interpolation: Interpolation,
    ) -> Self {
        Self {
            missing: s.missing,
            interpolation: s.interpolated.then_some(interpolation),
            approximate: s.approximate,
            conditional: s.conditional,
            scenario: s.scenario,
            realtime: s.realtime,
        }
    }
}

impl Engine {
    /// Read the graph counts without allocating a second network.
    pub fn info(&self) -> Inventory<'_> {
        let street = self.network.street();
        let layer = self.network.transit();
        let (through_trips, required_reboardings) = layer.map_or((0, 0), |l| l.trip_links());
        Inventory {
            through_trips,
            required_reboardings,
            profile: self.network.access_profile().as_str(),
            osm_stairs: self.network.has_stair_data(),
            version: env!("CARGO_PKG_VERSION"),
            graph_format: viafold_kernel::GRAPH_FORMAT,
            snapshots: &self.snapshots,
            vertices: street.n_vertices(),
            directed_edges: street.n_edges(),
            restrictions: street.n_restrictions(),
            feeds: layer.map_or(&[][..], |l| l.feed_ids()),
            dropped_trips: layer
                .into_iter()
                .flat_map(|l| l.feed_ids().iter().zip(l.feed_reports()))
                .map(|(id, report)| FeedExclusions::new(id, report.dropped_trips))
                .collect(),
            stops: layer.map_or(0, |l| l.n_stops()),
            linked_stops: layer.map_or(0, |l| l.n_linked_stops()),
            pathways: layer.map_or(0, |l| l.n_pathways()),
            unpriced_pathways: layer.map_or(0, |l| l.n_unpriced_paths()),
            station_connectors: layer.map_or(0, |l| l.n_station_connectors()),
            patterns: layer.map_or(0, |l| l.n_patterns()),
            services: layer.map_or(0, |l| l.n_services()),
            frequencies: layer.is_some_and(|l| l.has_frequencies()),
            agency_timezone: layer.map(|l| l.agency_timezone()),
            transfer_rules: layer.map_or(0, |l| l.n_transfer_rules()),
            unsupported_trip_links: layer.map_or(0, |l| l.unsupported_trip_links()),
        }
    }

    /// Return None for a valid feed where this trip does not run that day.
    /// Trips are looked up by their raw GTFS ID within a named feed.
    pub fn timetable(&self, q: &TimetableRequest) -> Result<Option<Timetable<'_>>, String> {
        let layer = self.network.transit().ok_or("missing transit layer")?;
        if q.trip.trim().is_empty() || !layer.feed_ids().contains(&q.feed) {
            return Err("expected a known feed and nonempty trip ID".into());
        }
        let Some(v) = layer
            .vehicle(&q.feed, &q.trip, q.date)
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let periods: Vec<_> = v
            .frequencies()
            .map(|(start_s, end_s, headway_s, exact)| Period {
                start_s,
                end_s,
                headway_s,
                exact,
            })
            .collect();
        let calls = v
            .calls(q.interpolation == Interpolation::EqualStops)
            .map(|c| {
                let (_, stop) = c.stop.split_once(':').ok_or("missing stop scope")?;
                Ok::<_, String>(Call {
                    stop_sequence: c.stop_sequence,
                    stop,
                    name: c.name,
                    metro_node: c.metro_node,
                    arrival_s: c.arrival_s,
                    departure_s: c.departure_s,
                    wheelchair_boarding: c.wheelchair_boarding,
                    pickup: c.pickup,
                    drop_off: c.drop_off,
                    board: EventEvidence::from_source(c.board, q.interpolation),
                    alight: EventEvidence::from_source(c.alight, q.interpolation),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(Timetable {
            wheelchair_accessible: v.wheelchair_accessible(),
            route: v.route(),
            service: v.service(),
            headsign: v.headsign(),
            clock: if periods.is_empty() {
                "service_day"
            } else {
                "template_offset"
            },
            periods,
            calls,
        }))
    }
}
