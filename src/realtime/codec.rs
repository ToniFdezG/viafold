//! Selected GTFS-Realtime protobuf readers adapted for Viafold.
//! Modified for Viafold. Apache-2.0. Original attribution in licenses/journeys/NOTICE.
//! Viafold validates integer ranges, UTF-8, unique entities and feed scope.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
pub const MAXIMUM_ENTITIES: usize = 100_000;
pub const MAXIMUM_STOP_TIME_UPDATES: usize = 500_000;
// A two-byte empty selector can otherwise expand to hundreds of bytes.
// Charge every repeated nested item before growing its output vector.
const ALERT_ITEMS: usize = 32_768;

fn charge(items: &mut usize) -> Result<()> {
    *items = items
        .checked_sub(1)
        .ok_or_else(|| malformed("too many alert items"))?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(String);
impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GTFS-RT {}", self.0)
    }
}
impl std::error::Error for DecodeError {}
type Result<T> = std::result::Result<T, DecodeError>;
fn malformed(what: &str) -> DecodeError {
    DecodeError(format!("feed is malformed: {what}"))
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Header {
    pub version: String,
    pub incrementality: Option<u64>,
    pub timestamp: Option<u64>,
    pub feed_version: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TripDescriptor {
    pub trip_id: Option<String>,
    pub route_id: Option<String>,
    pub direction_id: Option<u32>,
    pub start_time: Option<String>,
    pub start_date: Option<String>,
    pub schedule_relationship: Option<u64>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct StopTimeEvent {
    pub delay: Option<i32>,
    pub time: Option<i64>,
    pub uncertainty: Option<i32>,
    pub scheduled_time: Option<i64>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct StopTimeUpdate {
    pub stop_sequence: Option<u32>,
    pub stop_id: Option<String>,
    pub arrival: Option<StopTimeEvent>,
    pub departure: Option<StopTimeEvent>,
    pub schedule_relationship: Option<u64>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct TripUpdate {
    pub trip: Option<TripDescriptor>,
    pub stop_time_updates: Vec<StopTimeUpdate>,
    pub timestamp: Option<u64>,
    pub delay: Option<i32>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntitySelector {
    pub agency_id: Option<String>,
    pub route_id: Option<String>,
    pub route_type: Option<i32>,
    pub trip: Option<TripDescriptor>,
    pub stop_id: Option<String>,
    pub direction_id: Option<u32>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    pub entity_id: String,
    pub active_periods: Vec<(Option<u64>, Option<u64>)>,
    pub informed_entities: Vec<EntitySelector>,
    pub cause: Option<u64>,
    pub effect: Option<u64>,
    pub severity: Option<u64>,
    pub url: Vec<Translation>,
    pub header: Vec<Translation>,
    pub description: Vec<Translation>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Feed {
    pub header: Header,
    pub trip_updates: Vec<TripUpdate>,
    pub alerts: Vec<Alert>,
    pub vehicle_positions: usize,
    /// Entities without a trip update, vehicle position or alert.
    pub other_entities: usize,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

const VARINT: u8 = 0;
const FIXED64: u8 = 1;
const LENGTH: u8 = 2;
const FIXED32: u8 = 5;

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn varint(&mut self) -> Result<u64> {
        let mut value = 0_u64;
        for shift in (0..64).step_by(7) {
            let byte = *self
                .bytes
                .get(self.at)
                .ok_or_else(|| malformed("truncated varint"))?;
            self.at += 1;
            if shift == 63 && byte > 1 {
                return Err(malformed("varint exceeds 64 bits"));
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(malformed("varint exceeds 64 bits"))
    }
    fn key(&mut self) -> Result<Option<(u64, u8)>> {
        if self.at == self.bytes.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let field = key >> 3;
        if field == 0 || field >= 1 << 29 {
            return Err(malformed("invalid field number"));
        }
        Ok(Some((field, (key & 7) as u8)))
    }
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(length)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| malformed("truncated field"))?;
        let value = &self.bytes[self.at..end];
        self.at = end;
        Ok(value)
    }
    fn delimited(&mut self) -> Result<&'a [u8]> {
        let length = usize::try_from(self.varint()?).map_err(|_| malformed("oversized field"))?;
        self.take(length)
    }
    fn skip(&mut self, wire: u8) -> Result<()> {
        match wire {
            VARINT => self.varint().map(drop),
            FIXED64 => self.take(8).map(drop),
            LENGTH => self.delimited().map(drop),
            FIXED32 => self.take(4).map(drop),
            // Groups are not part of GTFS-Realtime.
            _ => Err(malformed("unsupported wire type")),
        }
    }
}

// Typed readers check the wire type of every known field they consume.
fn expect(wire: u8, expected: u8) -> Result<()> {
    if wire == expected {
        Ok(())
    } else {
        Err(malformed("unexpected wire type for a known field"))
    }
}
fn unsigned(r: &mut Reader, wire: u8) -> Result<u64> {
    expect(wire, VARINT)?;
    r.varint()
}
// Protobuf int32 and int64 are two's complement varints, not zigzag.
fn int64(r: &mut Reader, wire: u8) -> Result<i64> {
    Ok(unsigned(r, wire)? as i64)
}
fn int32(r: &mut Reader, wire: u8) -> Result<i32> {
    i32::try_from(int64(r, wire)?).map_err(|_| malformed("invalid int32"))
}
fn string(r: &mut Reader, wire: u8) -> Result<String> {
    expect(wire, LENGTH)?;
    std::str::from_utf8(r.delimited()?)
        .map(str::to_owned)
        .map_err(|_| malformed("invalid UTF-8"))
}
fn message<'a>(r: &mut Reader<'a>, wire: u8) -> Result<Reader<'a>> {
    expect(wire, LENGTH)?;
    Ok(Reader::new(r.delimited()?))
}
fn boolean(r: &mut Reader, wire: u8) -> Result<bool> {
    Ok(unsigned(r, wire)? != 0)
}

fn header(mut r: Reader) -> Result<Header> {
    let mut h = Header::default();
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => h.version = string(&mut r, wire)?,
            2 => h.incrementality = Some(unsigned(&mut r, wire)?),
            3 => h.timestamp = Some(unsigned(&mut r, wire)?),
            4 => h.feed_version = Some(string(&mut r, wire)?),
            _ => r.skip(wire)?,
        }
    }
    Ok(h)
}

fn trip_descriptor(mut r: Reader) -> Result<TripDescriptor> {
    let mut t = TripDescriptor::default();
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => t.trip_id = Some(string(&mut r, wire)?),
            2 => t.start_time = Some(string(&mut r, wire)?),
            3 => t.start_date = Some(string(&mut r, wire)?),
            4 => t.schedule_relationship = Some(unsigned(&mut r, wire)?),
            5 => t.route_id = Some(string(&mut r, wire)?),
            6 => {
                t.direction_id = Some(
                    u32::try_from(unsigned(&mut r, wire)?)
                        .map_err(|_| malformed("invalid uint32"))?,
                )
            }
            _ => r.skip(wire)?,
        }
    }
    Ok(t)
}

fn stop_time_event(mut r: Reader) -> Result<StopTimeEvent> {
    let mut e = StopTimeEvent::default();
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => e.delay = Some(int32(&mut r, wire)?),
            2 => e.time = Some(int64(&mut r, wire)?),
            3 => e.uncertainty = Some(int32(&mut r, wire)?),
            4 => e.scheduled_time = Some(int64(&mut r, wire)?),
            _ => r.skip(wire)?,
        }
    }
    Ok(e)
}

fn stop_time_update(mut r: Reader) -> Result<StopTimeUpdate> {
    let mut u = StopTimeUpdate::default();
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => {
                u.stop_sequence = Some(
                    u32::try_from(unsigned(&mut r, wire)?)
                        .map_err(|_| malformed("invalid uint32"))?,
                )
            }
            2 => u.arrival = Some(stop_time_event(message(&mut r, wire)?)?),
            3 => u.departure = Some(stop_time_event(message(&mut r, wire)?)?),
            4 => u.stop_id = Some(string(&mut r, wire)?),
            5 => u.schedule_relationship = Some(unsigned(&mut r, wire)?),
            6 => return Err(malformed("stop_time_properties are unsupported")),
            _ => r.skip(wire)?,
        }
    }
    Ok(u)
}

fn trip_update(mut r: Reader, stop_updates: &mut usize) -> Result<TripUpdate> {
    let mut u = TripUpdate::default();
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => u.trip = Some(trip_descriptor(message(&mut r, wire)?)?),
            2 => {
                *stop_updates += 1;
                if *stop_updates > MAXIMUM_STOP_TIME_UPDATES {
                    return Err(DecodeError(format!(
                        "feed exceeds {MAXIMUM_STOP_TIME_UPDATES} stop predictions"
                    )));
                }
                u.stop_time_updates
                    .push(stop_time_update(message(&mut r, wire)?)?);
            }
            3 => {
                message(&mut r, wire)?;
            }
            4 => u.timestamp = Some(unsigned(&mut r, wire)?),
            5 => u.delay = Some(int32(&mut r, wire)?),
            6 => return Err(malformed("trip_properties are unsupported")),
            _ => r.skip(wire)?,
        }
    }
    Ok(u)
}

fn entity_selector(mut r: Reader) -> Result<EntitySelector> {
    let mut s = EntitySelector::default();
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => s.agency_id = Some(string(&mut r, wire)?),
            2 => s.route_id = Some(string(&mut r, wire)?),
            3 => s.route_type = Some(int32(&mut r, wire)?),
            4 => s.trip = Some(trip_descriptor(message(&mut r, wire)?)?),
            5 => s.stop_id = Some(string(&mut r, wire)?),
            6 => {
                s.direction_id = Some(
                    u32::try_from(unsigned(&mut r, wire)?)
                        .map_err(|_| malformed("invalid uint32"))?,
                )
            }
            _ => r.skip(wire)?,
        }
    }
    Ok(s)
}

fn time_range(mut r: Reader) -> Result<(Option<u64>, Option<u64>)> {
    let (mut start, mut end) = (None, None);
    while let Some((field, wire)) = r.key()? {
        match field {
            1 => start = Some(unsigned(&mut r, wire)?),
            2 => end = Some(unsigned(&mut r, wire)?),
            _ => r.skip(wire)?,
        }
    }
    if start.zip(end).is_some_and(|(a, b)| b <= a) {
        return Err(malformed("invalid alert time range"));
    }
    Ok((start, end))
}

/// Localized text in the language supplied by the feed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Translation {
    pub language: Option<String>,
    pub text: String,
}

fn translated(mut r: Reader, items: &mut usize) -> Result<Vec<Translation>> {
    let mut translations = Vec::new();
    while let Some((field, wire)) = r.key()? {
        if field != 1 {
            r.skip(wire)?;
            continue;
        }
        charge(items)?;
        let mut t = message(&mut r, wire)?;
        let (mut text, mut language) = (None, None);
        while let Some((field, wire)) = t.key()? {
            match field {
                1 => text = Some(string(&mut t, wire)?),
                2 => language = Some(string(&mut t, wire)?),
                _ => t.skip(wire)?,
            }
        }
        let text = text.ok_or_else(|| malformed("missing alert text"))?;
        translations.push(Translation { language, text });
    }
    Ok(translations)
}

fn alert(mut r: Reader, entity_id: String, items: &mut usize) -> Result<Alert> {
    charge(items)?;
    let mut a = Alert {
        entity_id,
        ..Alert::default()
    };
    while let Some((field, wire)) = r.key()? {
        if matches!(field, 1 | 5) {
            charge(items)?;
        }
        match field {
            1 => a.active_periods.push(time_range(message(&mut r, wire)?)?),
            5 => a
                .informed_entities
                .push(entity_selector(message(&mut r, wire)?)?),
            6 => a.cause = Some(unsigned(&mut r, wire)?),
            7 => a.effect = Some(unsigned(&mut r, wire)?),
            8 => a.url = translated(message(&mut r, wire)?, items)?,
            10 => a.header = translated(message(&mut r, wire)?, items)?,
            11 => a.description = translated(message(&mut r, wire)?, items)?,
            14 => a.severity = Some(unsigned(&mut r, wire)?),
            _ => r.skip(wire)?,
        }
    }
    Ok(a)
}

/// A complete trip-update feed. Do not mix partial revisions or repeat IDs.
pub(super) fn decode(bytes: &[u8]) -> Result<Feed> {
    let mut r = Reader::new(bytes);
    let mut feed = Feed::default();
    let mut header_seen = false;
    let mut ids = HashSet::new();
    let mut predictions = 0;
    let mut alert_items = ALERT_ITEMS;
    while let Some((tag, wire)) = r.key()? {
        match tag {
            1 if !header_seen => {
                feed.header = header(message(&mut r, wire)?)?;
                header_seen = true;
            }
            1 => return Err(malformed("duplicate header")),
            2 => {
                if ids.len() >= MAXIMUM_ENTITIES {
                    return Err(malformed("entity limit exceeded"));
                }
                let mut e = message(&mut r, wire)?;
                let mut id = String::new();
                let mut part = None;
                while let Some((field, kind)) = e.key()? {
                    match field {
                        1 => id = string(&mut e, kind)?,
                        2 => {
                            if boolean(&mut e, kind)? {
                                return Err(malformed(
                                    "deleted entities require differential updates",
                                ));
                            }
                        }
                        3..=5 => {
                            if part.is_some() {
                                return Err(malformed("conflicting entity types"));
                            }
                            part = Some((field, message(&mut e, kind)?));
                        }
                        _ => e.skip(kind)?,
                    }
                }
                if id.is_empty() || !ids.insert(id.clone()) {
                    return Err(malformed("missing or duplicate entity ID"));
                }
                match part {
                    Some((3, value)) => feed
                        .trip_updates
                        .push(trip_update(value, &mut predictions)?),
                    Some((4, _)) => feed.vehicle_positions += 1,
                    Some((5, value)) => feed.alerts.push(alert(value, id, &mut alert_items)?),
                    _ => feed.other_entities += 1,
                }
            }
            _ => r.skip(wire)?,
        }
    }
    if !matches!(feed.header.version.as_str(), "1.0" | "2.0") {
        return Err(malformed("unsupported or missing GTFS-Realtime version"));
    }
    if feed.header.incrementality.unwrap_or(0) != 0 {
        return Err(malformed("expected a FULL_DATASET feed"));
    }
    Ok(feed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headers_and_fields_reject_ambiguous_or_malformed_encodings() {
        let header = b"\x0a\x05\x0a\x03\x32\x2e\x30";
        let entity = b"\x12\x05\x0a\x01x\x22\x00";
        for bad in [
            &b"\x08\x01"[..],
            b"\x00",
            b"\x0a\x03\x0a\x01\xff",
            b"\x0a\x02\x08\x01",
            b"\x12\x01\xff",
            b"\x12\x02\x10\x01",
            b"\x12\x04\x22\x00\x2a\x00",
            b"\x12\x00",
            b"\x0b",
        ] {
            assert!(decode(bad).is_err());
        }
        assert!(decode(&[header.as_slice(), header].concat()).is_err());
        assert!(decode(&[header.as_slice(), entity, entity].concat()).is_err());
        let extension = b"\x28\x01\x39ABCDEFGH\x42\x01a\x4dABCD";
        let bytes = [header.as_slice(), extension, entity].concat();
        assert_eq!(decode(&bytes).unwrap().vehicle_positions, 1);
        let mut full = MAXIMUM_STOP_TIME_UPDATES;
        assert!(trip_update(Reader::new(b"\x12\x00"), &mut full).is_err());
        assert!(stop_time_update(Reader::new(b"\x32\x00")).is_err());
        assert!(trip_update(Reader::new(b"\x32\x00"), &mut 0).is_err());
        assert_eq!(
            int32(
                &mut Reader::new(b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01"),
                0
            )
            .unwrap(),
            -1
        );
    }

    #[test]
    fn nested_alert_allocations_share_a_budget_across_entities() {
        let raw = b"\x2a\x00\x52\x05\x0a\x03\x0a\x01a";
        let mut items = 3;
        let parsed = alert(Reader::new(raw), "a".into(), &mut items).unwrap();
        assert_eq!(parsed.header[0].text, "a");
        assert_eq!(items, 0);
        assert!(alert(Reader::new(raw), "b".into(), &mut items).is_err());
        assert!(alert(Reader::new(raw), "c".into(), &mut 2).is_err());
        assert!(time_range(Reader::new(b"\x08\x02\x10\x01")).is_err());
    }
}
