// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! GTFS tables as read from a feed, with string ids and raw values. How they
//! become a routable timetable (calendars for a date, missing times,
//! patterns) is decided by the transit layer, following R5.

use super::csv::{for_each_row, CsvError, Header, ReadError, Row};
use super::jparse::{parse_double, parse_int, INT_MISSING};
use super::zip::{Archive, Limits, ZipError};
use std::collections::{BTreeMap, HashMap};
use std::fmt;

#[derive(Debug)]
pub enum GtfsError {
    Zip(ZipError),
    Csv {
        file: &'static str,
        error: CsvError,
    },
    /// Why gtfs-lib fails loading the feed (see `validate`).
    GtfsLibFails(String),
    /// Why R5 fails building its transit layer from a feed that gtfs-lib
    /// loads.
    R5Fails(String),
    /// Feeds with errors of priority `HIGH`, and how many each has.
    HighPriority(Vec<(std::path::PathBuf, usize)>),
    /// A feed peabiru cannot read that gtfs-lib loads with errors of lower
    /// priority only, so that R5 builds a network from it.
    NotRead(Box<GtfsError>),
    /// An error in the feed read from `path`.
    InFeed {
        path: std::path::PathBuf,
        error: Box<GtfsError>,
    },
}

impl fmt::Display for GtfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GtfsError::Zip(e) => write!(f, "{e}"),
            GtfsError::Csv { file, error } => write!(f, "{file} {error}"),
            GtfsError::GtfsLibFails(why) | GtfsError::R5Fails(why) => f.write_str(why),
            GtfsError::NotRead(e) => write!(
                f,
                "{e} (the GTFS errors of this feed are not of priority HIGH, but peabiru cannot \
                 read it)"
            ),
            GtfsError::HighPriority(feeds) => {
                let list: Vec<String> = feeds
                    .iter()
                    .map(|(p, n)| {
                        format!(
                            "{} ({n} error{})",
                            p.display(),
                            if *n == 1 { "" } else { "s" }
                        )
                    })
                    .collect();
                write!(
                    f,
                    "high priority GTFS errors found in {}; network build failed",
                    list.join(", ")
                )
            }
            GtfsError::InFeed { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for GtfsError {}

impl GtfsError {
    /// `error`, in the feed read from `path`.
    pub(crate) fn in_feed(path: &std::path::Path, error: GtfsError) -> Self {
        GtfsError::InFeed {
            path: path.to_path_buf(),
            error: Box::new(error),
        }
    }
}

impl From<ZipError> for GtfsError {
    fn from(e: ZipError) -> Self {
        GtfsError::Zip(e)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub stop_id: String,
    pub stop_code: String,
    /// Empty when blank.
    pub stop_name: String,
    /// NaN when blank or not a number (gtfs-lib's `getDoubleField`).
    pub lat: f64,
    pub lon: f64,
    /// 0 stop/platform, 1 station, 2 entrance, 3 generic node, 4 boarding
    /// area; 0 when blank, [`INT_MISSING`] when not a number.
    pub location_type: i32,
    pub parent_station: String,
    /// GTFS 0, 1 or 2. A child can inherit the parent's declaration.
    pub wheelchair_boarding: i32,
    /// -1 for no explicit policy, 0 via station, 1 directly from the street.
    pub stop_access: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub route_id: String,
    /// 0 when blank, [`INT_MISSING`] when not a number.
    pub route_type: i32,
    /// `agency_id`, `route_short_name` and `route_long_name`, empty when
    /// blank.
    pub agency_id: String,
    pub short_name: String,
    pub long_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trip {
    pub trip_id: String,
    /// `None` when blank.
    pub route_id: Option<String>,
    pub service_id: Option<String>,
    /// Empty when blank.
    pub shape_id: String,
    /// `direction_id`: 0 or 1; `None` when blank, unreadable or any other
    /// number (reported by `transit_patterns()`, never routed on).
    pub direction_id: Option<u8>,
    /// `block_id`: the vehicle block of the trip; `None` when blank
    /// (reported by `transit_vehicles()`, never routed on).
    pub block_id: Option<String>,
    /// Published passenger destination.
    pub headsign: Option<String>,
    /// GTFS 0 unknown, 1 accessible or 2 inaccessible.
    pub wheelchair_accessible: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StopTime {
    pub trip_id: String,
    /// Seconds after midnight of the service day; `None` when blank or not
    /// a time gtfs-lib reads (its `INT_MISSING`).
    pub arrival: Option<i32>,
    pub departure: Option<i32>,
    pub stop_id: String,
    /// 0 when blank, [`INT_MISSING`] when not a number.
    pub stop_sequence: i32,
    /// 0 regular, 1 none, 2 phone, 3 coordinate with driver; 0 when blank,
    /// other numbers as given.
    pub approximate: bool,
    pub pickup_type: i32,
    pub drop_off_type: i32,
    /// `shape_dist_traveled`, NaN when blank or missing (gtfs-lib's
    /// `getDoubleField`; a value out of range is kept, with a LOW error).
    /// R5 cuts a shape by these distances when they and the shape's are
    /// all numbers.
    pub shape_dist: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub service_id: String,
    /// Monday first: whether the day's value is the number 1, which is
    /// what R5 tests (`calendar.monday == 1`).
    pub days: [bool; 7],
    /// `yyyymmdd` as numbers, not checked to be dates: 0 when blank.
    pub start_date: i32,
    pub end_date: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarDate {
    pub service_id: String,
    /// `yyyymmdd`; `None` when blank (gtfs-lib keeps such a row under a
    /// null date, which no day matches).
    pub date: Option<u32>,
    /// 1 added, 2 removed; 0 when blank. Only 1 makes the service run.
    pub exception_type: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frequency {
    pub trip_id: String,
    /// Seconds; [`INT_MISSING`] when blank or not a time gtfs-lib reads,
    /// as R5 then keeps them.
    pub start_time: i32,
    pub end_time: i32,
    /// 0 when blank.
    pub headway_secs: i32,
    /// `exact_times` is 1 (R5 ignores it; only peabiru's
    /// `trip_options()` reads it).
    pub exact_times: bool,
}

/// An optional transfers.txt row before IDs have been scoped to the feed.
#[derive(Clone, Debug)]
pub struct Connection {
    pub stops: [String; 2],
    pub routes: [String; 2],
    pub trips: [String; 2],
    pub kind: i32,
    pub minimum: i32,
}

/// One declared station connection before namespace and parent checks.
#[derive(Clone, Debug)]
pub struct Pathway {
    pub id: String,
    pub from: String,
    pub to: String,
    pub mode: i32,
    pub both: i32,
    pub length: Option<f64>,
    pub time: Option<i32>,
    pub steps: Option<i32>,
    pub slope: Option<f64>,
    pub width: Option<f64>,
    pub signs: [String; 2],
}

/// The tables of one feed.
#[derive(Debug, Clone, Default)]
pub struct Feed {
    /// `feed_info.feed_id` of the first record, when it has one.
    pub feed_id: Option<String>,
    pub stops: Vec<Stop>,
    pub routes: Vec<Route>,
    pub trips: Vec<Trip>,
    pub stop_times: Vec<StopTime>,
    pub calendars: Vec<Calendar>,
    pub calendar_dates: Vec<CalendarDate>,
    pub frequencies: Vec<Frequency>,
    /// `agency.txt` rows as `(agency_id, agency_name)`, both empty when
    /// blank.
    pub agencies: Vec<(String, String)>,
    pub clocks: Vec<String>,
    pub connections: Vec<Connection>,
    pub pathways: Vec<Pathway>,
    /// `shapes.txt`: the points of each shape as `(lon, lat)`, by
    /// `shape_pt_sequence` (a repeated sequence keeps the last row, as in
    /// gtfs-lib's map).
    pub shapes: HashMap<String, BTreeMap<i32, (f64, f64)>>,
    /// Per shape and sequence, the point's `shape_dist_traveled` (NaN when
    /// blank or missing), kept like the points.
    pub shape_dists: HashMap<String, BTreeMap<i32, f64>>,
    /// Trips with a GTFS-Flex stop time (gtfs-lib's `flexTripIds`): R5
    /// leaves them out of the timetable.
    pub flex_trips: std::collections::HashSet<String>,
}

/// gtfs-lib's `getTimeField` on a value that is not blank: `H:M:S` split
/// as Java's `String.split(":")` splits (trailing empty parts dropped), each
/// part read by `Integer.parseInt`, and `h * 3600 + m * 60 + s` in Java's
/// wrapping `int` arithmetic; `None` where gtfs-lib records a
/// `TimeParseError` and keeps `INT_MISSING`. Out-of-range parts (`25:61:00`)
/// are kept, as gtfs-lib keeps them (with a `RangeError`).
pub(crate) fn gtfs_time(s: &str) -> Option<i32> {
    let mut parts: Vec<&str> = s.split(':').collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    let [h, m, sec] = parts[..] else {
        return None;
    };
    let (h, m, sec) = (parse_int(h)?, parse_int(m)?, parse_int(sec)?);
    let v = h
        .wrapping_mul(3600)
        .wrapping_add(m.wrapping_mul(60))
        .wrapping_add(sec);
    // a value that wraps to INT_MISSING is read by R5 as missing
    (v != INT_MISSING).then_some(v)
}

/// The value getters of gtfs-lib's `Entity.Loader` for one record: what a
/// blank value, a value that does not parse and a missing column (read as
/// blank by javacsv) become. The errors gtfs-lib records are listed by
/// `validate`; here only the values matter.
struct Fields<'a, 'r> {
    h: &'a Header,
    r: &'a Row<'r>,
}

impl<'a> Fields<'a, '_> {
    fn str(&self, col: &str) -> &'a str {
        self.r.get(self.h.col(col))
    }

    fn opt(&self, col: &str) -> Option<&'a str> {
        Some(self.str(col)).filter(|s| !s.is_empty())
    }

    fn string(&self, col: &str) -> String {
        self.str(col).to_string()
    }

    /// `getIntField(col, _, _, _, default)`.
    fn int(&self, col: &str, default: i32) -> i32 {
        self.opt(col)
            .map_or(default, |s| parse_int(s).unwrap_or(INT_MISSING))
    }

    /// `getDoubleField`.
    fn double(&self, col: &str) -> f64 {
        self.opt(col).and_then(parse_double).unwrap_or(f64::NAN)
    }

    /// `getTimeField`, `None` for `INT_MISSING`.
    fn time(&self, col: &str) -> Option<i32> {
        self.opt(col).and_then(gtfs_time)
    }
}

impl Feed {
    // Viafold's standalone preflight reuses only these two tables. It
    // never materializes a second stop_times.txt to check pathways.
    pub(crate) fn station_tables(&mut self, a: &Archive) -> Result<(), GtfsError> {
        table(a, "pathways.txt", |f| {
            let float = |name| f.opt(name).map(|_| f.double(name));
            let integer = |name| f.opt(name).map(|_| f.int(name, INT_MISSING));
            self.pathways.push(Pathway {
                id: f.string("pathway_id"),
                from: f.string("from_stop_id"),
                to: f.string("to_stop_id"),
                mode: f.int("pathway_mode", -1),
                both: f.int("is_bidirectional", -1),
                length: float("length"),
                time: integer("traversal_time"),
                steps: integer("stair_count"),
                slope: float("max_slope"),
                width: float("min_width"),
                signs: [
                    f.string("signposted_as"),
                    f.string("reversed_signposted_as"),
                ],
            });
        })?;
        table(a, "stops.txt", |f| {
            if f.opt("stop_id").is_none() {
                return; // MissingKeyError: not kept
            }
            self.stops.push(Stop {
                stop_code: f.string("stop_code"),
                stop_id: f.string("stop_id"),
                stop_name: f.string("stop_name"),
                lat: f.double("stop_lat"),
                lon: f.double("stop_lon"),
                location_type: f.int("location_type", 0),
                parent_station: f.string("parent_station"),
                wheelchair_boarding: f.int("wheelchair_boarding", 0),
                stop_access: f.int("stop_access", -1),
            });
        })?;

        Ok(())
    }

    /// Read a feed from the bytes of a GTFS zip file, with bounds on how
    /// far the archive may expand, also saying how the archive is laid out
    /// (for the warnings about feeds with ignored errors). Errors name the
    /// file, `path`.
    pub(crate) fn read_zip_checked(
        path: &std::path::Path,
        bytes: std::borrow::Cow<'_, [u8]>,
        limits: Limits,
    ) -> Result<(Feed, ArchiveLayout), GtfsError> {
        Archive::with_limits(bytes, limits)
            .map_err(GtfsError::from)
            .and_then(|a| Ok((Self::from_archive(&a)?, ArchiveLayout::of(&a))))
            .map_err(|error| GtfsError::in_feed(path, error))
    }

    /// The tables of a feed, every value read as gtfs-lib's loaders read it
    /// (see [`Fields`]): a blank or unreadable value takes gtfs-lib's
    /// default rather than failing, so that every feed gtfs-lib loads is
    /// read. Records gtfs-lib does not keep (no key) are left out. Fails
    /// only on a missing required table or a file javacsv refuses.
    pub fn from_archive(a: &Archive) -> Result<Feed, GtfsError> {
        let mut feed = Feed::default();

        table(a, "agency.txt", |f| {
            feed.clocks.push(f.string("agency_timezone"));
            feed.agencies
                .push((f.string("agency_id"), f.string("agency_name")));
        })?;

        table(a, "transfers.txt", |f| {
            feed.connections.push(Connection {
                stops: [f.string("from_stop_id"), f.string("to_stop_id")],
                routes: [f.string("from_route_id"), f.string("to_route_id")],
                trips: [f.string("from_trip_id"), f.string("to_trip_id")],
                kind: f.int("transfer_type", 0),
                minimum: f.int("min_transfer_time", -1),
            });
        })?;
        feed.station_tables(a)?;
        let mut first_info = true;
        table(a, "feed_info.txt", |f| {
            // FeedInfo.Loader: the first record sets the feed id
            if std::mem::take(&mut first_info) {
                feed.feed_id = f.opt("feed_id").map(str::to_string);
            }
        })?;

        table(a, "routes.txt", |f| {
            if f.opt("route_id").is_none() {
                return;
            }
            feed.routes.push(Route {
                route_id: f.string("route_id"),
                route_type: f.int("route_type", 0),
                agency_id: f.string("agency_id"),
                short_name: f.string("route_short_name"),
                long_name: f.string("route_long_name"),
            });
        })?;

        table(a, "trips.txt", |f| {
            if f.opt("trip_id").is_none() {
                return;
            }
            feed.trips.push(Trip {
                trip_id: f.string("trip_id"),
                route_id: f.opt("route_id").map(str::to_string),
                service_id: f.opt("service_id").map(str::to_string),
                shape_id: f.string("shape_id"),
                direction_id: f
                    .opt("direction_id")
                    .and_then(parse_int)
                    .and_then(|d| u8::try_from(d).ok())
                    .filter(|&d| d <= 1),
                headsign: f.opt("trip_headsign").map(str::to_string),
                wheelchair_accessible: f.int("wheelchair_accessible", 0),
                block_id: f.opt("block_id").map(str::to_string),
            });
        })?;

        // StopTime.Loader.detectRowIsFlex: a table with a GTFS-Flex column,
        // a row with a value in one
        let mut table_has_flex = None;
        table(a, "stop_times.txt", |f| {
            if f.opt("trip_id").is_none() {
                return; // belongs to no trip
            }
            let has_flex = *table_has_flex.get_or_insert_with(|| {
                super::validate::FLEX_FIELDS
                    .iter()
                    .any(|c| f.h.col(c).is_some())
            });
            if has_flex
                && super::validate::FLEX_FIELDS
                    .iter()
                    .any(|c| f.opt(c).is_some())
            {
                feed.flex_trips.insert(f.string("trip_id"));
            }
            feed.stop_times.push(StopTime {
                trip_id: f.string("trip_id"),
                arrival: f.time("arrival_time"),
                departure: f.time("departure_time"),
                stop_id: f.string("stop_id"),
                stop_sequence: f.int("stop_sequence", 0),
                approximate: f.int("timepoint", 1) != 1,
                pickup_type: f.int("pickup_type", 0),
                drop_off_type: f.int("drop_off_type", 0),
                shape_dist: f.double("shape_dist_traveled"),
            });
        })?;

        const DAYS: [&str; 7] = [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ];
        table(a, "calendar.txt", |f| {
            let mut days = [false; 7];
            for (d, name) in days.iter_mut().zip(DAYS) {
                *d = f.int(name, 0) == 1;
            }
            feed.calendars.push(Calendar {
                service_id: f.string("service_id"),
                days,
                start_date: f.int("start_date", 0),
                end_date: f.int("end_date", 0),
            });
        })?;

        table(a, "calendar_dates.txt", |f| {
            feed.calendar_dates.push(CalendarDate {
                service_id: f.string("service_id"),
                date: f.opt("date").and_then(super::validate::basic_iso_date),
                exception_type: f.int("exception_type", 0),
            });
        })?;

        table(a, "frequencies.txt", |f| {
            feed.frequencies.push(Frequency {
                trip_id: f.string("trip_id"),
                start_time: f.time("start_time").unwrap_or(INT_MISSING),
                end_time: f.time("end_time").unwrap_or(INT_MISSING),
                headway_secs: f.int("headway_secs", 0),
                exact_times: f.int("exact_times", 0) == 1,
            });
        })?;

        // Shapes are only drawn (transit_network_to_sf()), never
        // routed on.
        table(a, "shapes.txt", |f| {
            let Some(id) = f.opt("shape_id") else {
                return;
            };
            let seq = f.int("shape_pt_sequence", 0);
            let point = (f.double("shape_pt_lon"), f.double("shape_pt_lat"));
            let dist = f.double("shape_dist_traveled");
            feed.shape_dists
                .entry(id.to_string())
                .or_default()
                .insert(seq, dist);
            match feed.shapes.get_mut(id) {
                Some(s) => {
                    s.insert(seq, point);
                }
                None => {
                    feed.shapes
                        .insert(id.to_string(), BTreeMap::from([(seq, point)]));
                }
            }
        })?;
        Ok(feed)
    }
}

/// The tables looked up in a feed: `agency.txt` and those read into a
/// [`Feed`].
const TABLES: [&str; 12] = [
    "pathways.txt",
    "transfers.txt",
    "agency.txt",
    "feed_info.txt",
    "stops.txt",
    "routes.txt",
    "trips.txt",
    "stop_times.txt",
    "calendar.txt",
    "calendar_dates.txt",
    "frequencies.txt",
    "shapes.txt",
];

/// How a feed's archive is laid out, in the two ways that make gtfs-lib
/// report an error of priority `HIGH` in a feed that peabiru can read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ArchiveLayout {
    /// Entries of the tables found in a subfolder rather than at the root
    /// (gtfs-lib's `TableInSubdirectoryError`), in [`TABLES`] order.
    pub tables_in_subfolder: Vec<String>,
    /// No `agency.txt` anywhere (gtfs-lib's `NoAgencyInFeedError`).
    pub no_agency: bool,
}

impl ArchiveLayout {
    fn of(a: &Archive) -> Self {
        ArchiveLayout {
            tables_in_subfolder: TABLES
                .iter()
                .filter_map(|&t| a.find(t).filter(|e| e.name != t))
                .map(|e| e.name.clone())
                .collect(),
            no_agency: a.find("agency.txt").is_none(),
        }
    }
}

/// Stream the records of one file of the archive into `f`. A missing table
/// has no records, as for gtfs-lib (which records a `MissingTableError` of
/// priority `MEDIUM` for a required one and loads the feed).
fn table(a: &Archive, name: &'static str, mut f: impl FnMut(&Fields)) -> Result<(), GtfsError> {
    let Some(e) = a.find(name) else {
        return Ok(());
    };
    match for_each_row::<()>(&a.read(e)?, |h, _, r| {
        f(&Fields { h, r });
        Ok(())
    }) {
        Ok(_) => Ok(()),
        Err(ReadError::Csv(error)) => Err(GtfsError::Csv { file: name, error }),
        Err(ReadError::Callback(())) => unreachable!("the callback does not fail"),
    }
}
