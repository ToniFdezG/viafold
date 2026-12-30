// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The errors conveyal gtfs-lib (as bundled in R5 7.6) records while it
//! loads a GTFS feed: `GTFSFeed.loadFromFile` with the table loaders of
//! `com.conveyal.gtfs.model` and `PostLoadValidator`. A network is not
//! built when any issue has priority `HIGH`. Standalone validation
//! uses GPWv4.11 for the advisory check of stop locations.
//!
//! The loaders are ported field by field, in gtfs-lib's order, with its
//! quirks: a value missing from a required column is an `EmptyFieldError`
//! on every row (javacsv reads an absent column as empty, so gtfs-lib's
//! `MissingColumnError` never happens); a reference is checked the first
//! time a value is seen in a column, across the whole feed; a column read
//! twice (`from_stop_id`, `trip_id`, ...) reports an empty value twice;
//! `line` counts records, the header being line 1.
//!
//! Where gtfs-lib throws instead of recording an error, this returns an
//! error saying so ([`Outcome::Fails`]).

use super::csv::{for_each_row, Header, ReadError, Row};
use super::feed::{
    self as schedule,
    sequences::{order, push},
};
use super::jparse::{clock_parts, parse_double, parse_int, INT_MISSING};
use super::zip::{Archive, Limits};
use std::collections::BTreeMap;
use std::hash::{BuildHasherDefault, Hasher};

/// The hash of rustc's `FxHasher`: much faster than SipHash on the short
/// ids of a feed, and nothing here depends on the order of a map.
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes(c.try_into().expect("8 bytes")));
        }
        for &b in chunks.remainder() {
            self.add(u64::from(b));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

impl Fx {
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Fx>>;
type HashSet<K> = std::collections::HashSet<K, BuildHasherDefault<Fx>>;

/// gtfs-lib's `Priority` of an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GtfsErrorPriority {
    /// `HIGH`: a network is not built from the feed.
    High,
    /// `MEDIUM`.
    Medium,
    /// `LOW`.
    Low,
    /// `UNKNOWN` (gtfs-lib's `GeneralError`).
    Unknown,
}

impl GtfsErrorPriority {
    /// The name of the priority: `"HIGH"`, `"MEDIUM"`, `"LOW"` or `"UNKNOWN"`.
    pub fn as_str(self) -> &'static str {
        match self {
            GtfsErrorPriority::High => "HIGH",
            GtfsErrorPriority::Medium => "MEDIUM",
            GtfsErrorPriority::Low => "LOW",
            GtfsErrorPriority::Unknown => "UNKNOWN",
        }
    }
}

/// One GTFS error: an error gtfs-lib recorded while
/// loading a feed. Made by [`gtfs_errors`](crate::gtfs_errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GtfsFeedError {
    file: Option<String>,
    line: i32,
    error_type: &'static str,
    field: Option<String>,
    id: Option<String>,
    priority: GtfsErrorPriority,
}

impl GtfsFeedError {
    /// `file`: the table, without `.txt` (such as `"stops"`).
    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
    }

    /// `line`: the record, counting the header as line 1 (a quoted value
    /// with a line break is still one record); 0 for errors about a whole
    /// table or feed.
    pub fn line(&self) -> i32 {
        self.line
    }

    /// `type`: gtfs-lib's error class, such as `"DuplicateKeyError"`.
    pub fn error_type(&self) -> &'static str {
        self.error_type
    }

    /// `field`: the column, when the error has one.
    pub fn field(&self) -> Option<&str> {
        self.field.as_deref()
    }

    /// `id`: the key or entity concerned, for the errors that carry one
    /// (duplicate keys, suspect stop locations).
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// `priority`.
    pub fn priority(&self) -> GtfsErrorPriority {
        self.priority
    }
}

/// The result of validating one feed.
pub(crate) enum Outcome {
    /// gtfs-lib loads the feed, recording these errors.
    Errors(Vec<GtfsFeedError>),
    /// gtfs-lib throws while loading the feed (or Viafold cannot tell what
    /// it records): why.
    Fails(String),
}

/// Columns of a `stop_times.txt` row that make it a GTFS-Flex stop time.
pub(crate) const FLEX_FIELDS: [&str; 6] = [
    "start_pickup_drop_off_window",
    "end_pickup_drop_off_window",
    "location_id",
    "location_group_id",
    "pickup_booking_rule_id",
    "drop_off_booking_rule_id",
];

/// A stop as `PostLoadValidator` sees it.
struct StopRec {
    line: i64,
    location_type: i32,
    parent_station: Option<String>,
    lat: f64,
    lon: f64,
    /// Whether `stop_name` has a value.
    named: bool,
}

/// A trip as `GTFSFeed.findPatterns` sees it.
struct TripRec {
    line: i64,
    route: Option<String>,
    shape: Option<String>,
}

/// A stop time as `GTFSFeed.findPatterns` sees it: its row, its stop (an
/// index into `Feed.stop_names`) and its pickup and drop-off types.
#[derive(Clone, Copy)]
struct StopTimeRec {
    sequence: i32,
    line: i64,
    stop: Option<u32>,
    pickup: i32,
    drop_off: i32,
}

/// The feed being loaded: what gtfs-lib keeps in `GTFSFeed`.
#[derive(Default)]
struct Feed {
    errors: Vec<GtfsFeedError>,
    /// `GTFSFeed.transitIds`: the values already checked, by column.
    transit_ids: HashMap<&'static str, HashSet<String>>,
    feed_info_seen: bool,
    agencies: BTreeMap<String, ()>,
    /// Service ids with a calendar, and the dates of their exceptions
    /// (`None` for an empty date).
    calendars: HashSet<Option<String>>,
    services: HashMap<Option<String>, HashSet<Option<u32>>>,
    fares: HashMap<Option<String>, bool>,
    routes: HashSet<String>,
    stops: BTreeMap<String, StopRec>,
    trips: HashMap<String, TripRec>,
    /// Only single-point shapes fail the post-load check. Some(n) is
    /// the sole sequence number so far, None means two or more.
    shapes: HashMap<String, Option<i32>>,
    flex_groups: HashSet<Option<String>>,
    /// The ids of the GTFS-Flex zones of `locations.geojson`.
    locations: HashSet<String>,
    /// Trips with a GTFS-Flex stop time.
    flex_trips: BTreeMap<Option<String>, ()>,
    /// Stop times per trip by `stop_sequence`, a repeated sequence keeping
    /// the last row.
    /// A blank trip ID uses the empty string, which cannot occur as a
    /// present key. It still receives all normal field diagnostics.
    stop_times: HashMap<String, Vec<StopTimeRec>>,
    /// The stop ids of `stop_times.txt`, interned.
    stop_index: HashMap<String, u32>,
    stop_names: Vec<String>,
    fail: Option<String>,
}

impl Feed {
    fn intern_stop(&mut self, id: &str) -> u32 {
        if let Some(&i) = self.stop_index.get(id) {
            return i;
        }
        let i = self.stop_names.len() as u32;
        self.stop_names.push(id.to_string());
        self.stop_index.insert(id.to_string(), i);
        i
    }
}

/// A failure: what gtfs-lib throws.
fn fails(f: &mut Feed, why: String) {
    if f.fail.is_none() {
        f.fail = Some(why);
    }
}

impl Feed {
    fn push(
        &mut self,
        file: &str,
        line: i64,
        error_type: &'static str,
        field: Option<&str>,
        id: Option<&str>,
        priority: GtfsErrorPriority,
    ) {
        self.errors.push(GtfsFeedError {
            file: Some(file.to_string()),
            // GTFSError.line is a long; kept as an int
            line: line as i32,
            error_type,
            field: field.map(str::to_string),
            id: id.map(str::to_string),
            priority,
        });
    }
}

/// The columns a [`Table`] has looked up: the address and length of each
/// name asked for, and its index in the header.
type ColumnCache = std::cell::RefCell<Vec<((usize, usize), Option<usize>)>>;

/// One table being read: gtfs-lib's `Entity.Loader` field getters.
struct Table<'a, 'r> {
    name: &'static str,
    row: i64,
    h: &'a Header,
    r: &'a Row<'r>,
    /// Columns already looked up in `h`, by the address of their name.
    cols: &'a ColumnCache,
}

impl<'a> Table<'a, '_> {
    /// `h.col(col)`, remembered across the rows of the table.
    fn col(&self, col: &'static str) -> Option<usize> {
        let key = (col.as_ptr() as usize, col.len());
        let mut cols = self.cols.borrow_mut();
        if let Some(&(_, c)) = cols.iter().find(|e| e.0 == key) {
            return c;
        }
        let c = self.h.col(col);
        cols.push((key, c));
        c
    }

    /// `getFieldCheckRequired`: `None` when empty, an `EmptyFieldError`
    /// when also required.
    fn field(&self, f: &mut Feed, col: &'static str, required: bool) -> Option<String> {
        self.value(f, col, required).map(str::to_string)
    }

    /// [`Table::field`] without a copy.
    fn value(&self, f: &mut Feed, col: &'static str, required: bool) -> Option<&'a str> {
        let v = self.r.get(self.col(col));
        if v.is_empty() {
            if required {
                f.push(
                    self.name,
                    self.row,
                    "EmptyFieldError",
                    Some(col),
                    None,
                    GtfsErrorPriority::Medium,
                );
            }
            None
        } else {
            Some(v)
        }
    }

    fn range(&self, f: &mut Feed, min: f64, max: f64, actual: f64) {
        if actual < min || actual > max {
            f.push(
                self.name,
                self.row,
                "RangeError",
                None,
                None,
                GtfsErrorPriority::Low,
            );
        }
    }

    fn int(
        &self,
        f: &mut Feed,
        col: &'static str,
        required: bool,
        min: i32,
        max: i32,
        default: i32,
    ) -> i32 {
        let Some(s) = self.value(f, col, required) else {
            return default;
        };
        match parse_int(s) {
            Some(v) => {
                self.range(f, f64::from(min), f64::from(max), f64::from(v));
                v
            }
            None => {
                f.push(
                    self.name,
                    self.row,
                    "NumberParseError",
                    Some(col),
                    None,
                    GtfsErrorPriority::High,
                );
                INT_MISSING
            }
        }
    }

    fn double(&self, f: &mut Feed, col: &'static str, required: bool, min: f64, max: f64) -> f64 {
        let Some(s) = self.value(f, col, required) else {
            return f64::NAN;
        };
        match parse_double(s) {
            Some(v) => {
                self.range(f, min, max, v);
                v
            }
            None => {
                f.push(
                    self.name,
                    self.row,
                    "NumberParseError",
                    Some(col),
                    None,
                    GtfsErrorPriority::High,
                );
                f64::NAN
            }
        }
    }

    /// `getTimeField`: `H:M:S`, split as Java's `String.split(":")` does
    /// (trailing empty parts dropped).
    fn time(&self, f: &mut Feed, col: &'static str, required: bool) -> Option<i32> {
        let s = self.value(f, col, required)?;
        match clock_parts(s) {
            Some(v) => {
                self.range(f, 0.0, 72.0, f64::from(v[0]));
                self.range(f, 0.0, 59.0, f64::from(v[1]));
                self.range(f, 0.0, 59.0, f64::from(v[2]));
                schedule::seconds(v)
            }
            None => {
                f.push(
                    self.name,
                    self.row,
                    "TimeParseError",
                    Some(col),
                    None,
                    GtfsErrorPriority::Medium,
                );
                None
            }
        }
    }

    /// `getDateField`: `LocalDate.parse(s, BASIC_ISO_DATE)`. A value it
    /// cannot parse throws `DateTimeParseException`, which gtfs-lib does
    /// not catch (it catches `IllegalArgumentException`): the load fails.
    fn date(&self, f: &mut Feed, col: &'static str, required: bool) -> Option<u32> {
        let s = self.value(f, col, required)?;
        match basic_iso_date(s) {
            Some(d) => {
                self.range(f, 2000.0, 2100.0, f64::from(d / 10000));
                Some(d)
            }
            None => {
                fails(
                    f,
                    format!(
                        "{}.txt line {}: {col} '{s}' is not a date written YYYYMMDD, and \
                         the feed cannot be read",
                        self.name, self.row
                    ),
                );
                None
            }
        }
    }

    fn url(&self, f: &mut Feed, col: &'static str, required: bool) {
        if let Some(s) = self.value(f, col, required) {
            if !java_url_ok(s) {
                f.push(
                    self.name,
                    self.row,
                    "URLParseError",
                    Some(col),
                    None,
                    GtfsErrorPriority::Low,
                );
            }
        }
    }

    /// `getRefField`: the value, checked the first time it is seen in this
    /// column anywhere in the feed.
    fn reference(
        &self,
        f: &mut Feed,
        col: &'static str,
        required: bool,
        exists: impl Fn(&Feed, &str) -> bool,
    ) -> Option<&'a str> {
        let s = self.value(f, col, required)?;
        let seen = f.transit_ids.entry(col).or_default();
        if !seen.contains(s) {
            seen.insert(s.to_string());
            if !exists(f, s) {
                f.push(
                    self.name,
                    self.row,
                    "ReferentialIntegrityError",
                    Some(col),
                    None,
                    GtfsErrorPriority::High,
                );
            }
        }
        Some(s)
    }
}

/// Java's `LocalDate.parse(s, DateTimeFormatter.BASIC_ISO_DATE)`: eight
/// digits making a date, optionally followed by an offset (`Z`, `+hh`,
/// `+hhmm`, `+hhmmss`); the date as `yyyymmdd`.
pub(crate) fn basic_iso_date(s: &str) -> Option<u32> {
    if s.len() < 8 || !s.is_char_boundary(8) || !s.as_bytes()[..8].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let (date, offset) = s.split_at(8);
    let d: u32 = date.parse().ok()?;
    crate::transit::matrix::check_date(d).ok()?;
    let offset_ok = match offset.as_bytes() {
        [] | [b'Z'] => true,
        [b'+' | b'-', rest @ ..] => {
            let ok_len = matches!(rest.len(), 2 | 4 | 6);
            ok_len
                && rest.iter().all(u8::is_ascii_digit)
                && rest.chunks(2).enumerate().all(|(i, c)| {
                    let v = u32::from(c[0] - b'0') * 10 + u32::from(c[1] - b'0');
                    if i == 0 {
                        v <= 18
                    } else {
                        v <= 59
                    }
                })
        }
        _ => false,
    };
    offset_ok.then_some(d)
}

/// Whether `new java.net.URL(s)` accepts `s` (Java 21): a scheme with a
/// built-in handler and, for the hierarchical ones, a valid port and IPv6
/// literal; a `jar:` URL needs `!/`.
fn java_url_ok(s: &str) -> bool {
    let s = s.trim_matches(|c: char| c <= ' ');
    let s = if s.len() >= 4 && s[..4].eq_ignore_ascii_case("url:") {
        &s[4..]
    } else {
        s
    };
    let Some(colon) = s.find([':', '/']).filter(|&i| s.as_bytes()[i] == b':') else {
        return false;
    };
    let scheme = s[..colon].to_ascii_lowercase();
    let valid = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'));
    if !valid {
        return false;
    }
    let rest = &s[colon + 1..];
    match scheme.as_str() {
        "http" | "https" | "ftp" | "file" | "jrt" | "jmod" => {
            let Some(after) = rest.strip_prefix("//") else {
                return true;
            };
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            let authority = &after[..end];
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            let port = if let Some(v6) = host.strip_prefix('[') {
                let Some(close) = v6.find(']') else {
                    return false;
                };
                let inner = &v6[..close];
                if inner.is_empty()
                    || !inner
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
                {
                    return false;
                }
                match &v6[close + 1..] {
                    "" => None,
                    p => match p.strip_prefix(':') {
                        Some(p) => Some(p),
                        None => return false,
                    },
                }
            } else {
                host.rsplit_once(':').map(|(_, p)| p)
            };
            match port {
                None | Some("") => true,
                Some(p) => parse_int(p).is_some_and(|v| v >= -1),
            }
        }
        "jar" => rest.contains("!/"),
        "mailto" => true,
        _ => false,
    }
}

/// gtfs-lib's `Entity.Loader.loadTable`: the entry `name.txt` at the root,
/// else every entry whose name ends in it (each one a
/// `TableInSubdirectoryError`, the last one read); a missing required
/// table is a `MissingTableError` (also when found in a subfolder); an
/// empty file is two `EmptyTableError`s, a header alone one.
fn load_table(
    f: &mut Feed,
    a: &Archive,
    name: &'static str,
    required: bool,
    mut row_fn: impl FnMut(&mut Feed, &Table),
) -> Result<(), String> {
    let file = format!("{name}.txt");
    let mut entry = a.entries.iter().rev().find(|e| e.name == file);
    if entry.is_none() {
        for e in &a.entries {
            if e.name.ends_with(&file) {
                entry = Some(e);
                f.push(
                    name,
                    0,
                    "TableInSubdirectoryError",
                    None,
                    None,
                    GtfsErrorPriority::High,
                );
            }
        }
        if required {
            f.push(
                name,
                0,
                "MissingTableError",
                None,
                None,
                GtfsErrorPriority::Medium,
            );
        }
    }
    let Some(entry) = entry else {
        return Ok(());
    };
    let mut row = 1i64;
    let cols = std::cell::RefCell::new(Vec::new());
    let header = for_each_row(a, entry, |h, _, r| {
        row += 1;
        let t = Table {
            name,
            row,
            h,
            r,
            cols: &cols,
        };
        row_fn(f, &t);
    });
    match header {
        Ok(None) => f.push(
            name,
            0,
            "EmptyTableError",
            None,
            None,
            GtfsErrorPriority::Medium,
        ),
        Ok(Some(_)) => {}
        Err(ReadError::Csv(e)) => return Err(format!("{file} {e}")),
        Err(ReadError::Zip(e)) => return Err(e.to_string()),
    }
    if row < 2 {
        f.push(
            name,
            0,
            "EmptyTableError",
            None,
            None,
            GtfsErrorPriority::Medium,
        );
    }
    Ok(())
}

/// The errors gtfs-lib records loading the feed in `bytes` (see the module
/// documentation).
pub(crate) fn validate(bytes: &[u8], target: Option<&mut schedule::Feed>) -> Outcome {
    // Graph compilation builds the station paths immediately after
    // validation. Only standalone diagnostics need a separate check.
    validate_archive(bytes, None, target)
}

fn validate_archive(
    bytes: &[u8],
    diagnostics: Option<&mut GtfsReport>,
    target: Option<&mut schedule::Feed>,
) -> Outcome {
    let a = match Archive::with_limits(bytes, Limits::default()) {
        Ok(a) => a,
        Err(e) => return Outcome::Fails(e.to_string()),
    };
    let mut f = Feed::default();
    if let Err(e) = load_all(&mut f, &a, target) {
        return Outcome::Fails(e);
    }
    let standalone = diagnostics.is_some();
    post_load(&mut f, diagnostics);
    if let Some(why) = f.fail {
        return Outcome::Fails(why);
    }
    if standalone && a.find("pathways.txt").is_some() {
        let mut nodes = super::feed::Feed::default();
        if nodes.station_tables(&a).is_err() || !crate::transit::station::Paths::valid_feed(&nodes)
        {
            f.push(
                "pathways",
                0,
                "InvalidStationPaths",
                None,
                None,
                GtfsErrorPriority::High,
            );
        }
    }
    Outcome::Errors(f.errors)
}

fn load_all(
    f: &mut Feed,
    a: &Archive,
    mut target: Option<&mut schedule::Feed>,
) -> Result<(), String> {
    load_table(f, a, "feed_info", false, |f, t| {
        t.value(f, "feed_id", false);
        t.value(f, "feed_publisher_name", true);
        t.url(f, "feed_publisher_url", true);
        t.value(f, "feed_lang", true);
        t.date(f, "feed_start_date", false);
        t.date(f, "feed_end_date", false);
        t.value(f, "feed_version", false);
        if !f.feed_info_seen {
            f.feed_info_seen = true;
        } else {
            f.push(
                t.name,
                t.row,
                "GeneralError",
                None,
                None,
                GtfsErrorPriority::Unknown,
            );
        }
    })?;

    load_table(f, a, "agency", true, |f, t| {
        let id = t.field(f, "agency_id", false);
        t.value(f, "agency_name", true);
        t.url(f, "agency_url", true);
        t.value(f, "agency_lang", false);
        t.value(f, "agency_email", false);
        t.value(f, "agency_phone", false);
        t.value(f, "agency_timezone", true);
        t.url(f, "agency_fare_url", false);
        t.url(f, "agency_branding_url", false);
        let id = id.unwrap_or_else(|| "NONE".to_string());
        if f.agencies.insert(id.clone(), ()).is_some() {
            f.push(
                t.name,
                t.row,
                "DuplicateKeyError",
                Some("agency_id"),
                Some(&id),
                GtfsErrorPriority::Medium,
            );
        }
    })?;

    load_table(f, a, "calendar", false, |f, t| {
        let id = t.field(f, "service_id", true);
        f.services.entry(id.clone()).or_default();
        if f.calendars.contains(&id) {
            f.push(
                t.name,
                t.row,
                "DuplicateKeyError",
                Some("service_id"),
                id.as_deref(),
                GtfsErrorPriority::Medium,
            );
            return;
        }
        f.calendars.insert(id);
        for day in [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ] {
            t.int(f, day, true, 0, 1, 0);
        }
        t.int(f, "start_date", true, 18_500_101, 22_001_231, 0);
        t.int(f, "end_date", true, 18_500_101, 22_001_231, 0);
    })?;

    load_table(f, a, "calendar_dates", false, |f, t| {
        let id = t.field(f, "service_id", true);
        f.services.entry(id.clone()).or_default();
        let date = t.date(f, "date", true);
        if f.services[&id].contains(&date) {
            let Some(d) = date else {
                fails(
                    f,
                    format!(
                        "calendar_dates.txt line {}: a second empty date for service '{}' makes \
                     the feed unreadable",
                        t.row,
                        id.as_deref().unwrap_or("null")
                    ),
                );
                return;
            };
            let key = format!(
                "({},{:04}-{:02}-{:02})",
                id.as_deref().unwrap_or("null"),
                d / 10000,
                (d / 100) % 100,
                d % 100
            );
            f.push(
                t.name,
                t.row,
                "DuplicateKeyError",
                Some("(service_id, date)"),
                Some(&key),
                GtfsErrorPriority::Medium,
            );
        } else {
            f.services.get_mut(&id).expect("just added").insert(date);
            t.int(f, "exception_type", true, 1, 2, 0);
        }
    })?;
    if f.services.contains_key(&None) {
        fails(
            f,
            "a calendar or calendar_dates row without service_id makes the feed \
                  unreadable (its services cannot be stored)"
                .to_string(),
        );
    }

    load_table(f, a, "fare_attributes", false, |f, t| {
        let id = t.field(f, "fare_id", true);
        if f.fares.get(&id) == Some(&true) {
            f.push(
                t.name,
                t.row,
                "DuplicateKeyError",
                Some("fare_id"),
                id.as_deref(),
                GtfsErrorPriority::Medium,
            );
            return;
        }
        f.fares.insert(id, true);
        t.double(f, "price", true, 0.0, f64::from(i32::MAX));
        t.value(f, "currency_type", true);
        t.int(f, "payment_method", true, 0, 1, 0);
        t.int(f, "transfers", false, 0, 10, i32::MAX);
        t.int(f, "transfer_duration", false, 0, 24 * 60 * 60, 0);
    })?;

    load_table(f, a, "fare_rules", false, |f, t| {
        let id = t.field(f, "fare_id", true);
        if !f.fares.contains_key(&id) {
            f.push(
                t.name,
                t.row,
                "ReferentialIntegrityError",
                Some("fare_id"),
                None,
                GtfsErrorPriority::High,
            );
        }
        f.fares.entry(id).or_insert(false);
        for c in ["route_id", "origin_id", "destination_id", "contains_id"] {
            t.value(f, c, false);
        }
    })?;
    if f.fares.contains_key(&None) {
        fails(
            f,
            "a fare_attributes or fare_rules row without fare_id makes the feed \
                  unreadable (its fares cannot be stored)"
                .to_string(),
        );
    }

    load_table(f, a, "routes", true, |f, t| {
        let id = t.field(f, "route_id", true);
        let agency = t.reference(f, "agency_id", false, |f, s| f.agencies.contains_key(s));
        let found = agency.is_some_and(|s| f.agencies.contains_key(s));
        if !found && f.agencies.is_empty() {
            f.push(
                "agency",
                0,
                "NoAgencyInFeedError",
                Some("agency_id"),
                None,
                GtfsErrorPriority::High,
            );
        }
        for c in ["route_short_name", "route_long_name", "route_desc"] {
            t.value(f, c, false);
        }
        t.int(f, "route_type", true, 0, 1500, 0);
        t.url(f, "route_url", false);
        t.value(f, "route_color", false);
        t.value(f, "route_text_color", false);
        t.url(f, "route_branding_url", false);
        match id {
            None => f.push(
                t.name,
                t.row,
                "MissingKeyError",
                Some("route_id"),
                None,
                GtfsErrorPriority::Medium,
            ),
            Some(id) => {
                if !f.routes.insert(id.clone()) {
                    f.push(
                        t.name,
                        t.row,
                        "DuplicateKeyError",
                        Some("route_id"),
                        Some(&id),
                        GtfsErrorPriority::Medium,
                    );
                }
            }
        }
    })?;

    load_table(f, a, "shapes", false, |f, t| {
        let id = t.value(f, "shape_id", true);
        let lat = t.double(f, "shape_pt_lat", true, -90.0, 90.0);
        let lon = t.double(f, "shape_pt_lon", true, -180.0, 180.0);
        let seq = t.int(f, "shape_pt_sequence", true, 0, i32::MAX, 0);
        let distance = t.double(f, "shape_dist_traveled", false, 0.0, f64::MAX);
        if let Some(id) = id {
            if let Some(feed) = &mut target {
                feed.point(id, seq, [lon, lat], distance);
            }
            match f.shapes.get_mut(id) {
                Some(first) if *first != Some(seq) => *first = None,
                Some(_) => (),
                None => {
                    f.shapes.insert(id.to_owned(), Some(seq));
                }
            }
        }
    })?;

    if let Some(feed) = &mut target {
        feed.finish_shapes();
    }

    load_table(f, a, "stops", true, |f, t| {
        let id = t.field(f, "stop_id", true);
        t.value(f, "stop_code", false);
        let location_type = t.int(f, "location_type", false, 0, 4, 0);
        let named = t.value(f, "stop_name", location_type <= 2).is_some();
        t.value(f, "stop_desc", false);
        t.value(f, "zone_id", false);
        t.url(f, "stop_url", false);
        let coords_required = location_type <= 2;
        let lat = t.double(f, "stop_lat", coords_required, -90.0, 90.0);
        let lon = t.double(f, "stop_lon", coords_required, -180.0, 180.0);
        let parent_station = t.field(f, "parent_station", location_type >= 2);
        t.value(f, "stop_timezone", false);
        t.int(f, "wheelchair_boarding", false, 0, 2, 0);
        let access = t.int(f, "stop_access", false, 0, 1, -1);
        if access != -1 && (location_type != 0 || parent_station.is_none()) {
            f.push(
                "stops",
                t.row,
                "InvalidStopAccess",
                Some("stop_access"),
                None,
                GtfsErrorPriority::High,
            );
        }
        match id {
            None => f.push(
                t.name,
                t.row,
                "MissingKeyError",
                Some("stop_id"),
                None,
                GtfsErrorPriority::Medium,
            ),
            Some(id) => {
                let rec = StopRec {
                    line: t.row,
                    location_type,
                    parent_station,
                    lat,
                    lon,
                    named,
                };
                if f.stops.insert(id.clone(), rec).is_some() {
                    f.push(
                        t.name,
                        t.row,
                        "DuplicateKeyError",
                        Some("stop_id"),
                        Some(&id),
                        GtfsErrorPriority::Medium,
                    );
                }
            }
        }
    })?;

    load_table(f, a, "trips", true, |f, t| {
        t.double(f, "safe_duration_factor", false, 1.0, 10.0);
        t.double(f, "safe_duration_offset", false, 0.0, 3600.0);
        let route = t.field(f, "route_id", true);
        t.value(f, "service_id", true);
        let id = t.field(f, "trip_id", true);
        for c in ["trip_headsign", "trip_short_name"] {
            t.value(f, c, false);
        }
        t.int(f, "direction_id", false, 0, 1, 0);
        t.value(f, "block_id", false);
        let shape = t.field(f, "shape_id", false);
        t.int(f, "bikes_allowed", false, 0, 2, 0);
        t.int(f, "wheelchair_accessible", false, 0, 2, 0);
        match id {
            None => f.push(
                t.name,
                t.row,
                "MissingKeyError",
                Some("trip_id"),
                None,
                GtfsErrorPriority::Medium,
            ),
            Some(id) => {
                let rec = TripRec {
                    line: t.row,
                    route,
                    shape,
                };
                if f.trips.insert(id.clone(), rec).is_some() {
                    f.push(
                        t.name,
                        t.row,
                        "DuplicateKeyError",
                        Some("trip_id"),
                        Some(&id),
                        GtfsErrorPriority::Medium,
                    );
                }
            }
        }
        t.reference(f, "service_id", true, |f, s| {
            f.services.contains_key(&Some(s.to_string()))
        });
        t.reference(f, "route_id", true, |f, s| f.routes.contains(s));
    })?;

    load_table(f, a, "frequencies", false, |f, t| {
        let trip = t.reference(f, "trip_id", true, |f, s| f.trips.contains_key(s));
        if !trip.is_some_and(|s| f.trips.contains_key(s)) {
            fails(
                f,
                format!(
                    "frequencies.txt line {}: a trip_id missing from trips.txt makes the feed \
                 unreadable",
                    t.row
                ),
            );
            return;
        }
        t.time(f, "start_time", true);
        t.time(f, "end_time", true);
        t.int(f, "headway_secs", true, 1, 24 * 60 * 60, 0);
        t.int(f, "exact_times", false, 0, 1, 0);
    })?;

    // FlexLocationStreamer.loadLocationsJson: the entry at the root only
    if let Some(e) = a
        .entries
        .iter()
        .rev()
        .find(|e| e.name == "locations.geojson")
    {
        let bytes = a.read(e).map_err(|e| e.to_string())?;
        match super::flex::read_locations(&bytes) {
            Ok(super::flex::Locations::Zones(ids)) => f.locations = ids.into_iter().collect(),
            Ok(super::flex::Locations::Unsupported) => {
                // the zones already read are dropped, one error recorded
                f.errors.push(GtfsFeedError {
                    file: Some("locations.geojson".to_string()),
                    line: -1,
                    error_type: "UnsupportedFlexError",
                    field: Some("geometry".to_string()),
                    id: None,
                    priority: GtfsErrorPriority::Medium,
                });
            }
            Err(
                super::flex::LocationsError::Fails(why) | super::flex::LocationsError::Unread(why),
            ) => return Err(why),
        }
    }

    load_table(f, a, "location_groups", false, |f, t| {
        let id = t.field(f, "location_group_id", true);
        t.value(f, "location_group_name", false);
        f.flex_groups.insert(id);
    })?;
    load_table(f, a, "location_group_stops", false, |f, t| {
        let group = t.field(f, "location_group_id", true);
        let stop = t.field(f, "stop_id", true);
        // feed.stops.containsKey(stopId): MapDB refuses a null key
        let Some(stop) = stop else {
            fails(
                f,
                format!(
                    "location_group_stops.txt line {}: a row without stop_id makes the feed \
                     unreadable",
                    t.row
                ),
            );
            return;
        };
        if f.stops.contains_key(&stop) {
            // group.stop_ids.add(stopId) on the group of the row
            if !f.flex_groups.contains(&group) {
                fails(
                    f,
                    format!(
                        "location_group_stops.txt line {}: a location_group_id missing from \
                         location_groups.txt makes the feed unreadable",
                        t.row
                    ),
                );
            }
        } else {
            // FlexGroupStop.Loader.referenceError, whether the id is a zone
            // or nothing
            f.push(
                t.name,
                t.row,
                "ReferentialIntegrityError",
                Some("stop_id"),
                None,
                GtfsErrorPriority::High,
            );
        }
    })?;
    // location_groups.putAll(groups): MapDB refuses a null key
    if f.flex_groups.contains(&None) {
        fails(
            f,
            "a location_groups row without location_group_id makes the feed unreadable (its \
             groups cannot be stored)"
                .to_string(),
        );
    }

    let mut calls = target.map(schedule::Feed::calls);
    let mut table_has_flex = false;
    load_table(f, a, "stop_times", true, |f, t| {
        if t.row == 2 {
            table_has_flex = FLEX_FIELDS.iter().any(|c| t.h.col(c).is_some());
        }
        let flex = table_has_flex && FLEX_FIELDS.iter().any(|c| !t.r.get(t.h.col(c)).is_empty());
        if flex {
            t.time(f, "start_pickup_drop_off_window", false);
            t.time(f, "end_pickup_drop_off_window", false);
            let location = t.field(f, "location_id", false);
            let group = t.field(f, "location_group_id", false);
            let pickup_rule = t.field(f, "pickup_booking_rule_id", false);
            let drop_off_rule = t.field(f, "drop_off_booking_rule_id", false);
            t.reference(f, "location_id", false, |f, s| f.locations.contains(s));
            t.reference(f, "location_group_id", false, |f, s| {
                f.flex_groups.contains(&Some(s.to_string()))
            });
            if location.is_some() == group.is_some() {
                f.push(
                    t.name,
                    t.row,
                    "UnsupportedFlexError",
                    None,
                    None,
                    GtfsErrorPriority::Medium,
                );
            }
            let window = |c: &str| {
                let v = t.r.get(t.h.col(c));
                clock_parts(v).is_some()
            };
            if !window("start_pickup_drop_off_window") || !window("end_pickup_drop_off_window") {
                f.push(
                    t.name,
                    t.row,
                    "UnsupportedFlexError",
                    None,
                    None,
                    GtfsErrorPriority::Medium,
                );
            }
            if pickup_rule.is_some() || drop_off_rule.is_some() {
                f.push(
                    t.name,
                    t.row,
                    "RestrictedBookingError",
                    Some("*_booking_rule_id"),
                    None,
                    GtfsErrorPriority::Medium,
                );
            }
        }
        let trip = t.value(f, "trip_id", true);
        let arrival = t.time(f, "arrival_time", false);
        let departure = t.time(f, "departure_time", false);
        let stop = t.value(f, "stop_id", false);
        let seq = t.int(f, "stop_sequence", true, 0, i32::MAX, 0);
        t.value(f, "stop_headsign", false);
        let pickup = t.int(f, "pickup_type", false, 0, 3, 0);
        let drop_off = t.int(f, "drop_off_type", false, 0, 3, 0);
        let shape_dist = t.double(f, "shape_dist_traveled", false, 0.0, f64::MAX);
        let approximate = t.int(f, "timepoint", false, 0, 1, 1) != 1;
        if let (Some(sink), Some(id)) = (&mut calls, trip) {
            sink.add(
                id,
                flex,
                schedule::StopTime {
                    stop_row: sink.stop_row(stop.unwrap_or_default()),
                    stop_sequence: seq,
                    arrival,
                    departure,
                    pickup_type: pickup,
                    drop_off_type: drop_off,
                    shape_dist,
                    approximate,
                },
            );
        }
        let rec = StopTimeRec {
            sequence: seq,
            line: t.row,
            stop: stop.map(|s| f.intern_stop(s)),
            pickup,
            drop_off,
        };
        push(&mut f.stop_times, trip.unwrap_or_default(), rec);
        t.reference(f, "trip_id", true, |f, s| f.trips.contains_key(s));
        if flex {
            // flexTripIds.add(trip_id): MapDB refuses a null key
            if trip.is_none() {
                fails(
                    f,
                    format!(
                        "stop_times.txt line {}: a GTFS-Flex stop time without trip_id makes \
                         the feed unreadable",
                        t.row
                    ),
                );
            }
            f.flex_trips.insert(trip.map(str::to_owned), ());
        } else {
            t.reference(f, "stop_id", true, |f, s| f.stops.contains_key(s));
        }
    })?;

    if let Some(sink) = calls {
        sink.finish();
    }
    order(&mut f.stop_times, |call| call.sequence);

    let mut pairs = HashSet::default();
    load_table(f, a, "transfers", false, |f, t| {
        let kind = t.int(f, "transfer_type", false, 0, 5, 0);
        t.int(f, "min_transfer_time", kind == 2, 0, i32::MAX, 0);
        let mut ids = [None, None];
        for (i, (stop, route, trip)) in [
            ("from_stop_id", "from_route_id", "from_trip_id"),
            ("to_stop_id", "to_route_id", "to_trip_id"),
        ]
        .into_iter()
        .enumerate()
        {
            let s = t.reference(f, stop, kind < 4, |f, x| f.stops.contains_key(x));
            let r = t.reference(f, route, false, |f, x| f.routes.contains(x));
            let id = t.reference(f, trip, false, |f, x| f.trips.contains_key(x));
            let Some(id) = id else {
                if kind >= 4 {
                    f.push(
                        t.name,
                        t.row,
                        "MissingLinkedTrip",
                        Some(trip),
                        None,
                        GtfsErrorPriority::High,
                    );
                }
                continue;
            };
            if r.is_some() && f.trips.get(id).is_some_and(|x| x.route.as_deref() != r) {
                f.push(
                    t.name,
                    t.row,
                    "TransferRouteMismatch",
                    Some(route),
                    None,
                    GtfsErrorPriority::High,
                );
            }
            if kind < 4 {
                continue;
            }
            ids[i] = Some(id.to_owned());
            let end = f
                .stop_times
                .get(id)
                .and_then(|calls| if i == 0 { calls.last() } else { calls.first() })
                .and_then(|call| call.stop)
                .map(|pos| f.stop_names[pos as usize].as_str());
            if end.is_none_or(|actual| {
                s.is_some_and(|selected| {
                    selected != actual
                        && f.stops
                            .get(actual)
                            .and_then(|v| v.parent_station.as_deref())
                            != Some(selected)
                })
            }) {
                f.push(
                    t.name,
                    t.row,
                    "LinkedTerminalMismatch",
                    Some(stop),
                    None,
                    GtfsErrorPriority::High,
                );
            }
        }
        if ids.iter().all(Option::is_some) && !pairs.insert(ids) {
            f.push(
                t.name,
                t.row,
                "DuplicateLinkedPair",
                Some("to_trip_id"),
                None,
                GtfsErrorPriority::High,
            );
        }
    })?;

    if let Some(why) = find_patterns_failure(f) {
        fails(f, why);
    }
    Ok(())
}

fn validate_positions(f: &mut Feed, report: &mut GtfsReport) {
    use super::population::{Cell, Grid};
    let grid = Grid::earth();
    let mut suspect = Vec::new();
    for (id, s) in &f.stops {
        // Generic indoor nodes and boarding areas need not have a
        // position. An absent optional field cannot be in a sparse area.
        if s.location_type >= 3 && s.lon.is_nan() && s.lat.is_nan() {
            continue;
        }
        match grid.cell(s.lon, s.lat) {
            Cell::Unknown => report.uncovered += 1,
            Cell::Populated => report.checked += 1,
            Cell::Sparse => {
                report.checked += 1;
                report.flagged += 1;
                suspect.push((id.clone(), s.line));
            }
            // Invalid positions keep their own diagnostics outside these counts.
            Cell::InvalidPosition => suspect.push((id.clone(), s.line)),
        }
    }
    for (id, line) in suspect {
        f.push(
            "stops",
            line,
            "SuspectStopLocationError",
            Some("stop_id"),
            Some(&id),
            GtfsErrorPriority::Medium,
        );
    }
}

/// `PostLoadValidator.validate`.
fn post_load(f: &mut Feed, diagnostics: Option<&mut GtfsReport>) {
    // validateCalendarServices
    if f.services.is_empty() {
        f.push(
            "calendar",
            0,
            "GeneralError",
            Some("service_id"),
            None,
            GtfsErrorPriority::Unknown,
        );
    }
    // validateParentStations: (location type, parent requirement, parent's
    // location type); 0 optional, 1 required, 2 forbidden
    const RULES: [(i32, u8, i32); 5] = [(0, 0, 1), (1, 2, 1), (2, 1, 1), (3, 1, 1), (4, 1, 0)];
    let mut found = Vec::new();
    for s in f.stops.values() {
        let Some(&(_, requirement, parent_type)) = RULES.iter().find(|r| r.0 == s.location_type)
        else {
            continue;
        };
        match &s.parent_station {
            None => {
                if requirement == 1 {
                    found.push((s.line, "EmptyFieldError", GtfsErrorPriority::Medium));
                }
            }
            Some(p) => {
                if requirement == 2 {
                    found.push((s.line, "ForbiddenFieldError", GtfsErrorPriority::Medium));
                }
                match f.stops.get(p) {
                    None => {
                        found.push((s.line, "ReferentialIntegrityError", GtfsErrorPriority::High))
                    }
                    Some(parent) => {
                        if parent.location_type != parent_type {
                            found.push((s.line, "RangeError", GtfsErrorPriority::Low));
                        }
                    }
                }
            }
        }
    }
    for (line, kind, p) in found {
        f.push("stops", line, kind, Some("parent_station"), None, p);
    }
    // Compilation consumes only high-priority errors. Never load the
    // advisory grid to build a graph.
    if let Some(report) = diagnostics {
        validate_positions(f, report);
    }
    // validateFlex
    let flex: Vec<Option<String>> = f.flex_trips.keys().cloned().collect();
    for trip in flex {
        let times: Vec<StopTimeRec> = f
            .stop_times
            .get(trip.as_deref().unwrap_or_default())
            .cloned()
            .unwrap_or_default();
        if times.len() != 2 {
            let line = trip
                .as_ref()
                .and_then(|t| f.trips.get(t))
                .map_or(-1, |r| r.line);
            f.push(
                "trips",
                line,
                "UnsupportedFlexError",
                Some("trip_id"),
                None,
                GtfsErrorPriority::Medium,
            );
        }
        for st in times {
            if st.stop.is_some() {
                f.push(
                    "stop_times",
                    st.line,
                    "UnsupportedFlexError",
                    Some("stop_id"),
                    None,
                    GtfsErrorPriority::Medium,
                );
            }
        }
    }
}

/// Java's `String.hashCode`: over the UTF-16 code units, `h * 31 + c`.
fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

/// The first element of a Guava `HashMultimap` value set (a
/// `java.util.HashSet` made for 2 values: a table of 4 slots, doubled when
/// it is more than three quarters full) after adding `ids`, distinct, in
/// this order: the one in the lowest bucket (`h ^ (h >>> 16)` of the
/// string hash), the first added within a bucket.
fn java_hash_set_first<'a>(ids: &[&'a str]) -> Option<&'a str> {
    let mut capacity = 4usize;
    while ids.len() > capacity / 4 * 3 {
        capacity *= 2;
    }
    let mask = (capacity - 1) as u32;
    ids.iter()
        .enumerate()
        .min_by_key(|&(i, id)| {
            let h = java_string_hash(id) as u32;
            ((h ^ (h >> 16)) & mask, i)
        })
        .map(|(_, id)| *id)
}

/// Where `GTFSFeed.findPatterns`, which gtfs-lib runs at the end of
/// loading when no error so far has priority `HIGH`, throws: a pattern's
/// first trip (in its `HashSet`) with a shape of a single point (JTS refuses
/// a line of one point), a stop time without `stop_id` (MapDB refuses a
/// null key), or a pattern whose first or last stop has no `stop_name`
/// (`namePatterns` compares the names).
fn find_patterns_failure(f: &Feed) -> Option<String> {
    if f.errors
        .iter()
        .any(|e| e.priority == GtfsErrorPriority::High)
    {
        return None;
    }
    type Key<'a> = (Option<&'a str>, Vec<Option<u32>>, Vec<i32>, Vec<i32>);
    let mut patterns: HashMap<Key, Vec<&str>> = HashMap::default();
    let mut order: Vec<Key> = Vec::new();
    let mut trip_ids: Vec<&String> = f.trips.keys().collect();
    trip_ids.sort(); // MapDB's map, by trip_id (UTF-16 order for BMP text)
    for id in trip_ids {
        let key_trip = Some(id.clone());
        if f.flex_trips.contains_key(&key_trip) {
            continue;
        }
        let times = f.stop_times.get(id).map_or(&[][..], Vec::as_slice);
        let key: Key = (
            f.trips[id].route.as_deref(),
            times.iter().map(|s| s.stop).collect(),
            times.iter().map(|s| s.pickup).collect(),
            times.iter().map(|s| s.drop_off).collect(),
        );
        let entry = patterns.entry(key.clone()).or_default();
        if entry.is_empty() {
            order.push(key);
        }
        entry.push(id);
    }
    let stop = |s: u32| f.stops.get(&f.stop_names[s as usize]);
    for key in &order {
        let first = java_hash_set_first(&patterns[key]).expect("a pattern has trips");
        let stops = &key.1;
        // new Pattern(): the first trip's geometry
        if let Some(shape) = &f.trips[first].shape {
            if f.shapes.get(shape).is_some_and(Option::is_some) {
                return Some(format!(
                    "shape '{shape}' of trip '{first}' has a single point, and cannot be \
                     drawn as a line (a shape needs at least two points)"
                ));
            }
        }
        if stops.len() > 1 && stops.contains(&None) {
            return Some(format!(
                "a stop time of trip '{first}' has no stop_id, and its stop cannot be looked \
                 up"
            ));
        }
        // namePatterns()
        let (Some(&from), Some(&to)) = (stops.first(), stops.last()) else {
            continue;
        };
        let (Some(from), Some(to)) = (from, to) else {
            return Some(format!(
                "a stop time of trip '{first}' has no stop_id, and its stop cannot be looked \
                 up"
            ));
        };
        if stops.contains(&None) {
            return Some(format!(
                "a stop time of trip '{first}' has no stop_id, and its stop cannot be looked \
                 up"
            ));
        }
        for (end, s) in [("first", from), ("last", to)] {
            if stop(s).is_some_and(|r| !r.named) {
                return Some(format!(
                    "stop '{}', the {end} stop of trip '{first}', has no stop_name, and \
                     the trip's pattern cannot be named",
                    f.stop_names[s as usize]
                ));
            }
        }
    }
    None
}

/// The errors the validator gtfs-lib (Conveyal) records while loading the
/// GTFS feed whose `.zip` is `zip` (one feed; call it once per feed).
/// `name` names the feed in errors.
///
/// Uses the same checks as [`gtfs_report`]. Location advisories use
/// an offline GPWv4.11 mask and may differ from earlier loaders.
/// An error when the zip
/// cannot be read, when gtfs-lib would fail on the feed instead of listing
/// its errors, and for a `locations.geojson` (GTFS-Flex zones)
/// that is not in UTF-8.
pub fn gtfs_errors(name: &str, zip: &[u8]) -> Result<Vec<GtfsFeedError>, crate::NetworkError> {
    gtfs_report(name, zip).map(|report| report.errors)
}

/// Standalone validation results for one feed. Counts apply to unique
/// stops with a valid position. Missing indoor positions are skipped.
#[derive(Debug, Default)]
pub struct GtfsReport {
    /// Diagnostics in the same order as [`gtfs_errors`].
    pub errors: Vec<GtfsFeedError>,
    /// Positions in cells with a population estimate.
    pub checked: usize,
    /// Checked positions that raised an advisory for low density.
    pub flagged: usize,
    /// Positions in cells without an estimate. These raise no advisory.
    pub uncovered: usize,
}

/// Run [`gtfs_errors`] and count the coverage of the population mask.
/// The name is used in errors. Unreadable archives fail as in [`gtfs_errors`].
pub fn gtfs_report(name: &str, zip: &[u8]) -> Result<GtfsReport, crate::NetworkError> {
    let mut report = GtfsReport::default();
    match validate_archive(zip, Some(&mut report), None) {
        Outcome::Errors(errors) => Ok(GtfsReport { errors, ..report }),
        Outcome::Fails(why) => Err(crate::NetworkError::gtfs(super::GtfsError::in_feed(
            std::path::Path::new(name),
            super::GtfsError::GtfsLibFails(why),
        ))),
    }
}
