//! GTFS-Realtime snapshots on a single local service day.
mod codec;
use crate::Engine;
use chrono::{NaiveDate, TimeZone};
use chrono_tz::Tz;
pub use codec::{Alert, EntitySelector, Translation, TripDescriptor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use viafold_kernel::{CallChange, CallUpdate, Network, Prediction, TripUpdate};

/// Input size limit for one complete, uncompressed protobuf message.
pub const MAX_SNAPSHOT_BYTES: usize = 32 * 1024 * 1024;
const META: &str = "viafold.realtime.v1";
const ALERTS: &str = "viafold.alerts.v1";

/// Optional maximum source age measured at a specific instant.
/// Both values use seconds. Use a fixed instant to reproduce an archived run.
#[derive(Clone, Copy, Debug)]
pub struct Freshness {
    /// Unix time when accepting this snapshot.
    pub as_of_s: u64,
    /// Maximum age in seconds, inclusive. Future timestamps are rejected.
    pub max_age_s: u64,
}
impl Freshness {
    fn check(&self, ts: u64) -> Result<(), String> {
        if self
            .as_of_s
            .checked_sub(ts)
            .is_none_or(|a| a > self.max_age_s)
        {
            return Err("expired or future GTFS-Realtime timestamp".into());
        }
        Ok(())
    }
}

/// Counts and source clock of an installed full dataset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotInfo {
    /// GTFS namespace.
    pub feed: String,
    /// Service day, YYYYMMDD.
    pub date: u32,
    /// SHA-256 of the entire uncompressed source message, lowercase hexadecimal.
    pub sha256: String,
    /// Optional version of the static GTFS feed named by the producer.
    pub feed_version: Option<String>,
    /// Unix seconds on the source message.
    pub timestamp_s: Option<u64>,
    /// Oldest of the dated predictions and their feed header, for expiry.
    pub oldest_timestamp_s: Option<u64>,
    /// Trips with stop or time changes.
    pub changed: usize,
    /// Canceled or deleted dated vehicles.
    pub cancelled: usize,
    /// Calls that cannot be used to board or alight.
    pub skipped: usize,
    /// Dated vehicles outside this service day.
    pub other_dates: usize,
    /// Alerts returned separately, without changing service.
    pub alerts: usize,
    /// Counted positions, never used to invent a journey time.
    pub vehicle_positions: usize,
    /// Entities outside the supported payloads.
    pub other_entities: usize,
}

impl SnapshotInfo {
    /// Compare complete bytes, including alert-only changes and equal timestamps.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        self.sha256 == fingerprint(bytes)
    }
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// An alert belongs to a feed snapshot, not automatically to every route.
#[derive(Debug, Serialize, Deserialize)]
pub struct Advisory {
    /// The local static feed namespace.
    pub feed: String,
    /// Snapshot service day.
    pub date: u32,
    /// Untrusted operator content. Display translations as plain text.
    pub alert: Alert,
}

pub(crate) fn installed(net: &Network) -> Result<Vec<SnapshotInfo>, String> {
    net.note(META)
        .map(|s| serde_json::from_str(s).map_err(|_| "invalid snapshot metadata".to_owned()))
        .transpose()
        .map(Option::unwrap_or_default)
}

// GTFS counts seconds from local noon minus 12 hours. Resolving civil
// midnight instead would shift absolute predictions on DST transition days.
pub(crate) fn epoch(zone: &str, date: u32) -> Result<i64, String> {
    let tz = zone
        .parse::<Tz>()
        .map_err(|_| "unknown agency IANA time zone")?;
    let noon = NaiveDate::from_ymd_opt((date / 10000) as i32, date / 100 % 100, date % 100)
        .and_then(|d| d.and_hms_opt(12, 0, 0))
        .and_then(|v| tz.from_local_datetime(&v).single())
        .ok_or("service day has no unambiguous local noon")?;
    Ok(noon.timestamp() - 43_200)
}

fn start_time(text: &str) -> Result<i32, String> {
    let mut parts = text.split(':');
    let mut field = |max: i32| {
        parts
            .next()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|v| (0..max).contains(v))
            .ok_or("invalid start_time")
    };
    let seconds = field(48)? * 3600 + field(60)? * 60 + field(60)?;
    if parts.next().is_some() {
        return Err("invalid start_time".into());
    }
    Ok(seconds)
}

fn event(e: codec::StopTimeEvent, origin: i64) -> Result<Prediction, String> {
    if e.uncertainty.is_some_and(|v| v < 0) || e.scheduled_time.is_some() {
        return Err("unsupported or invalid stop time fields".into());
    }
    if let Some(t) = e.time {
        let v = t
            .checked_sub(origin)
            .and_then(|n| i32::try_from(n).ok())
            .ok_or("event outside service clock")?;
        Ok(Prediction::Time(v))
    } else {
        e.delay
            .map(Prediction::Delay)
            .ok_or_else(|| "missing delay or absolute event time".to_owned())
    }
}

fn normalize(
    u: codec::TripUpdate,
    origin: i64,
    info: &mut SnapshotInfo,
) -> Result<TripUpdate, String> {
    let desc = u.trip.ok_or("missing trip descriptor")?;
    let cancelled = match desc.schedule_relationship.unwrap_or(0) {
        0 => false,
        3 | 7 => true,
        _ => return Err("unsupported trip schedule relationship".into()),
    };
    if cancelled {
        info.cancelled += 1;
    } else {
        info.changed += 1;
    }
    let mut calls = Vec::new();
    if !cancelled {
        for c in u.stop_time_updates {
            let change = match c.schedule_relationship.unwrap_or(0) {
                0 => CallChange::Predict {
                    arrival: c.arrival.map(|v| event(v, origin)).transpose()?,
                    departure: c.departure.map(|v| event(v, origin)).transpose()?,
                },
                1 => {
                    info.skipped += 1;
                    CallChange::Skip
                }
                2 if c.arrival.is_none() && c.departure.is_none() => CallChange::NoData,
                _ => return Err("unsupported stop schedule relationship".into()),
            };
            calls.push(CallUpdate {
                sequence: c.stop_sequence,
                stop: c.stop_id,
                change,
            });
        }
    }
    Ok(TripUpdate {
        trip: desc.trip_id.ok_or("trip_id is required")?,
        route: desc.route_id,
        direction: desc.direction_id,
        start_s: desc.start_time.as_deref().map(start_time).transpose()?,
        cancelled,
        delay_s: u.delay,
        calls,
    })
}

impl Engine {
    /// Snapshot metadata in installation order, without computing network statistics.
    pub fn snapshots(&self) -> &[SnapshotInfo] {
        &self.snapshots
    }

    /// Apply a complete GTFS-Realtime protobuf, sharing immutable graph data.
    /// A snapshot targets one feed and one scheduled service date. To replace it,
    /// derive a fresh view from the static engine. All checks precede publication.
    pub fn with_realtime(
        &self,
        feed: &str,
        date: u32,
        bytes: &[u8],
        freshness: Option<Freshness>,
    ) -> Result<Self, String> {
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err("GTFS-Realtime message exceeds 32 MiB".into());
        }
        let layer = self.network.transit().ok_or("missing transit layer")?;
        if self
            .snapshots
            .iter()
            .any(|s| s.date == date && s.feed == feed)
        {
            return Err("apply a replacement snapshot to the static graph".into());
        }
        viafold_kernel::validate_date(date).map_err(|e| e.to_string())?;
        let origin = epoch(layer.agency_timezone(), date)?;
        let decoded = codec::decode(bytes).map_err(|e| e.to_string())?;
        let timestamp_s = decoded.header.timestamp;
        if let Some(f) = freshness {
            f.check(timestamp_s.ok_or("missing snapshot timestamp")?)?;
        }
        let mut info = SnapshotInfo {
            feed: feed.to_owned(),
            date,
            timestamp_s,
            sha256: fingerprint(bytes),
            feed_version: decoded.header.feed_version,
            oldest_timestamp_s: timestamp_s,
            changed: 0,
            cancelled: 0,
            skipped: 0,
            other_dates: 0,
            alerts: decoded.alerts.len(),
            vehicle_positions: decoded.vehicle_positions,
            other_entities: decoded.other_entities,
        };
        let mut changes = Vec::with_capacity(decoded.trip_updates.len());
        for u in decoded.trip_updates {
            if let Some(day) = u.trip.as_ref().and_then(|t| t.start_date.as_ref()) {
                let key = day
                    .parse::<u32>()
                    .ok()
                    .filter(|d| day.len() == 8 && viafold_kernel::validate_date(*d).is_ok())
                    .ok_or("invalid start_date")?;
                if key != date {
                    info.other_dates += 1;
                    continue;
                }
            }
            if let (Some(check), Some(stamp)) = (freshness, u.timestamp) {
                check.check(stamp)?;
            }
            if let Some(stamp) = u.timestamp {
                info.oldest_timestamp_s = info.oldest_timestamp_s.map(|ts| ts.min(stamp));
            }
            changes.push(normalize(u, origin, &mut info)?);
        }
        let mut net = viafold_kernel::apply_trip_updates(&self.network, feed, date, &changes)
            .map_err(|e| e.to_string())?;
        let mut metadata = self.snapshots.clone();
        metadata.push(info);
        net.set_note(
            META,
            &serde_json::to_string(&metadata).map_err(|e| e.to_string())?,
        );
        if !decoded.alerts.is_empty() {
            let mut list = self.alerts()?;
            list.extend(decoded.alerts.into_iter().map(|alert| Advisory {
                feed: feed.to_owned(),
                date,
                alert,
            }));
            let packed = serde_json::to_string(&list).map_err(|e| e.to_string())?;
            if packed.len() > 8 * 1024 * 1024 {
                return Err("combined alert content exceeds 8 MiB".into());
            }
            net.set_note(ALERTS, &packed);
        }
        Self::new(net)
    }

    /// The complete, unfiltered alert evidence across installed snapshots.
    /// Select by feed, period and informed entity before presenting to a traveler.
    pub fn alerts(&self) -> Result<Vec<Advisory>, String> {
        self.network
            .note(ALERTS)
            .map(|s| serde_json::from_str(s).map_err(|_| "invalid alert data".to_owned()))
            .transpose()
            .map(Option::unwrap_or_default)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
