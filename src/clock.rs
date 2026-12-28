//! GTFS elapsed time, shared by calendar windows, predictions and clients.
use crate::{CancelToken, Engine, checkpoint};
use chrono::{DateTime, Datelike, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

/// One clock value. Civil labels must be unique in the agency's time zone.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockInput {
    /// Elapsed GTFS seconds on the anchor, from 0 through 172799.
    AtS(u32),
    /// A whole-second instant with Z or an explicit numeric offset.
    Instant(String),
    /// YYYY-MM-DDTHH:MM:SS in the agency's zone.
    Local(String),
    /// Unix seconds, independent of the agency's zone.
    UnixS(i64),
}

/// Convert up to 4096 values against one service date. Repeated inputs are valid.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockRequest {
    /// The service date in YYYYMMDD form. It can differ from the civil date.
    pub date: u32,
    /// Values in response order. An invalid entry fails the entire request.
    pub times: Vec<ClockInput>,
}

/// One resolved time. UTC and Unix representations derive from the same instant.
#[derive(Clone, Copy, Debug)]
pub struct ClockReading {
    /// Seconds since the supplied GTFS origin.
    pub at_s: u32,
    /// The instant in the agency's IANA zone with the actual UTC offset.
    pub local: DateTime<Tz>,
}

// Format both timestamps directly into the serializer. The batch holds
// one zoned instant per row and never stores two strings per conversion.
impl Serialize for ClockReading {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut row = serializer.serialize_struct("ClockReading", 4)?;
        row.serialize_field("at_s", &self.at_s)?;
        row.serialize_field("unix_s", &self.local.timestamp())?;
        row.serialize_field("local", &self.local)?;
        row.serialize_field("utc", &self.local.to_utc())?;
        row.end()
    }
}

/// A batch of clock conversions for a single agency time zone.
#[derive(Debug, Serialize)]
pub struct ServiceClock<'a> {
    /// Anchor service date, in YYYYMMDD form.
    pub date: u32,
    /// IANA name recorded in the graph.
    pub agency_timezone: &'a str,
    /// Unix seconds at local noon minus twelve elapsed hours.
    pub origin_unix_s: i64,
    /// One result per input, in order.
    pub times: Vec<ClockReading>,
}

pub(crate) struct ServiceDay {
    zone: Tz,
    pub date: NaiveDate,
    pub origin: i64,
}

impl ServiceDay {
    pub fn new(zone: &str, date: u32) -> Result<Self, String> {
        viafold_kernel::validate_date(date).map_err(|e| e.to_string())?;
        let zone = zone
            .parse::<Tz>()
            .map_err(|_| "unknown agency IANA time zone")?;
        let date = NaiveDate::from_ymd_opt((date / 10000) as i32, date / 100 % 100, date % 100)
            .ok_or("invalid service date")?;
        let origin = noon_origin(zone, date)?;
        Ok(Self { zone, date, origin })
    }

    pub fn origin_on(&self, date: NaiveDate) -> Result<i64, String> {
        noon_origin(self.zone, date).map_err(String::from)
    }

    fn resolve(&self, input: &ClockInput) -> Result<ClockReading, &'static str> {
        let unix = match input {
            ClockInput::AtS(at) => self.origin + i64::from(*at),
            ClockInput::UnixS(s) => *s,
            ClockInput::Instant(s) => absolute(s)?,
            ClockInput::Local(s) => {
                let label = local_label(s)?;
                match self.zone.from_local_datetime(&label) {
                    LocalResult::Single(t) => t.timestamp(),
                    LocalResult::Ambiguous(..) => {
                        return Err(
                            "ambiguous local time, supply an instant with an explicit UTC offset",
                        );
                    }
                    LocalResult::None => {
                        return Err("local time does not exist in the agency time zone");
                    }
                }
            }
        };
        let at_s = unix
            .checked_sub(self.origin)
            .filter(|s| (0..48 * 3600).contains(s))
            .ok_or("outside the 48-hour service clock, check the anchor date")?
            as u32;
        let utc = DateTime::<Utc>::from_timestamp_secs(unix).ok_or("invalid Unix seconds")?;
        let local = utc.with_timezone(&self.zone);
        // RFC 3339 cannot express historical second-resolution UTC offsets.
        if local.offset().fix().local_minus_utc() % 60 != 0
            || !(1..=9999).contains(&utc.year())
            || !(1..=9999).contains(&local.year())
        {
            return Err("instant or time zone offset outside RFC 3339 precision");
        }
        Ok(ClockReading { at_s, local })
    }
}

// Compute elapsed time on the UTC axis. Local midnight can be an
// hour away from this origin, or can itself be ambiguous or missing.
fn noon_origin(zone: Tz, day: NaiveDate) -> Result<i64, &'static str> {
    day.and_hms_opt(12, 0, 0)
        .and_then(|v| zone.from_local_datetime(&v).single())
        .map(|t| t.timestamp() - 43_200)
        .ok_or("service day has no unambiguous local noon")
}

// Chrono accepts fractional seconds, leap seconds and several relaxed
// separators. Reject them before parsing so no precision can be lost.
fn whole_second(s: &[u8]) -> bool {
    let mask = b"0000-00-00T00:00:00";
    s.len() == mask.len()
        && s.iter().zip(mask).all(|(&c, &m)| {
            if m == b'0' {
                c.is_ascii_digit()
            } else {
                c == m
            }
        })
        && s[17] < b'6'
}

fn local_label(s: &str) -> Result<NaiveDateTime, &'static str> {
    const ERR: &str = "expected a local time in YYYY-MM-DDTHH:MM:SS form";
    if !whole_second(s.as_bytes()) {
        return Err(ERR);
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").map_err(|_| ERR)
}

fn absolute(s: &str) -> Result<i64, &'static str> {
    const ERR: &str = "expected a whole-second instant with Z or a signed HH:MM offset";
    let Some((date, offset)) = s.as_bytes().split_at_checked(19) else {
        return Err(ERR);
    };
    if !whole_second(date)
        || !matches!(
            offset,
            b"Z" | [
                b'+' | b'-',
                b'0'..=b'9',
                b'0'..=b'9',
                b':',
                b'0'..=b'5',
                b'0'..=b'9'
            ]
        )
    {
        return Err(ERR);
    }
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.timestamp())
        .map_err(|_| ERR)
}

impl Engine {
    /// Translate between GTFS seconds, local time, UTC and Unix seconds.
    /// Requires a transit graph and a recognized agency time zone. Does
    /// not require scheduled service or prepare a routing calendar.
    pub fn clock(&self, q: &ClockRequest) -> Result<ServiceClock<'_>, String> {
        self.clock_with_cancel(q, &CancelToken::new())
    }

    /// As [clock](Self::clock), with cooperative cancellation.
    pub fn clock_with_cancel(
        &self,
        q: &ClockRequest,
        cancel: &CancelToken,
    ) -> Result<ServiceClock<'_>, String> {
        checkpoint(cancel)?;
        if !(1..=4096).contains(&q.times.len()) {
            return Err("expected 1 to 4096 clock values".into());
        }
        let layer = self
            .network
            .transit()
            .ok_or("clock requires a transit network")?;
        let zone = layer.agency_timezone();
        let day = ServiceDay::new(zone, q.date)?;
        let mut times = Vec::with_capacity(q.times.len());
        for (i, input) in q.times.iter().enumerate() {
            checkpoint(cancel)?;
            times.push(
                day.resolve(input)
                    .map_err(|reason| format!("times[{i}]: {reason}"))?,
            );
        }
        Ok(ServiceClock {
            date: q.date,
            agency_timezone: zone,
            origin_unix_s: day.origin,
            times,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn epoch(zone: &str, date: u32) -> Result<i64, String> {
        ServiceDay::new(zone, date).map(|d| d.origin)
    }
    #[test]
    fn service_day_reference_is_anchored_at_local_noon() {
        // Local noon moves from UTC-5 to UTC-4. The next local midnight
        // is not the reference for a 24:xx event on the preceding day.
        let start = |d| epoch("America/New_York", d).unwrap();
        assert_eq!(start(20260308) - start(20260307), 23 * 3600);
        assert_eq!(start(20261101) - start(20261031), 25 * 3600);
        assert_eq!(epoch("UTC", 20260715).unwrap() + 4 * 3600, start(20260715));
        assert!(epoch("Bad/Zone", 20260715).is_err());
    }
}
