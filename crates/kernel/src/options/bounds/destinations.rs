//! Exact lower bounds for destinations reached through a repeated street
//! walk. The owning Graph fixes all services, vehicles, through links,
//! transfer distances, interpolation and walking speed.
use super::{Bounds, Network, StopLeg, StopRows, Storage, INF};
use crate::options::search::Config;
use std::collections::VecDeque;
use std::mem::{size_of, size_of_val};
use std::sync::{Arc, Mutex};

mod pending;

const MAX_ENTRIES: usize = 64;
const MAX_PAYLOAD: usize = 2 * 1024 * 1024;
const MAX_ENTRY: usize = 256 * 1024;

/// All request-dependent values read by the reverse shortest path algorithm.
/// Include the charged egress times separately, after station allowances.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Limits {
    max_t: i32,
    max_rides: usize,
    board: u16,
    transfer: u16,
    walk: bool,
}

impl From<&Config> for Limits {
    fn from(cfg: &Config) -> Self {
        Self {
            max_t: cfg.max_t,
            max_rides: cfg.max_rides,
            board: cfg.timing.board_slack_s,
            transfer: cfg.timing.transfer_slack_s,
            walk: cfg.criteria.walk,
        }
    }
}

type Row = [u16; 3];

/// Keep both states of each stop together. The maximum in each column
/// is reserved for infinity. Every finite bound must fit exactly.
fn narrow(x: i32) -> Option<u16> {
    if x == INF {
        Some(u16::MAX)
    } else {
        u16::try_from(x).ok().filter(|&v| v < u16::MAX)
    }
}

fn widen(x: u16) -> i32 {
    if x == u16::MAX {
        INF
    } else {
        i32::from(x)
    }
}

fn pack([time, rides, walk]: [i32; 3]) -> Option<Row> {
    Some([narrow(time)?, narrow(rides)?, narrow(walk)?])
}

fn unpack(row: &Row) -> [i32; 3] {
    row.map(widen)
}

/// For a search without a walking objective the two walking bounds
/// are both zero. Check the property at the point of compression.
struct TimeBounds {
    seconds: [u16; 2],
    rides: [u8; 2],
}

impl TimeBounds {
    fn pack(off: [i32; 3], on: [i32; 3]) -> Option<Self> {
        fn count(x: i32) -> Option<u8> {
            if x == INF {
                Some(u8::MAX)
            } else {
                u8::try_from(x).ok().filter(|&n| n < u8::MAX)
            }
        }
        let [a, b, 0] = off else { return None };
        let [c, d, 0] = on else { return None };
        Some(Self {
            seconds: [narrow(a)?, narrow(c)?],
            rides: [count(b)?, count(d)?],
        })
    }

    #[inline]
    fn row(&self, state: usize) -> [i32; 3] {
        let rides = self.rides[state];
        [
            widen(self.seconds[state]),
            if rides == u8::MAX {
                INF
            } else {
                i32::from(rides)
            },
            0,
        ]
    }
}

enum Rows {
    Time(Box<[TimeBounds]>),
    Full(Box<[[Row; 2]]>),
}

fn encode<T>(
    rows: &StopRows,
    budget: usize,
    encode_pair: impl Fn([i32; 3], [i32; 3]) -> Option<T>,
) -> Option<Box<[T]>> {
    let count = rows.off.len();
    if count > budget / size_of::<T>() {
        return None;
    }
    let mut result = Vec::with_capacity(count);
    for (&off, &on) in rows.off.iter().zip(&rows.on) {
        result.push(encode_pair(off, on)?);
    }
    Some(result.into_boxed_slice())
}

#[derive(Clone)]
struct Key {
    limits: Limits,
    egress: Arc<[StopLeg]>,
}

impl Key {
    fn new(limits: Limits, egress: &[StopLeg]) -> Self {
        Self {
            limits,
            egress: egress.into(),
        }
    }

    fn matches(&self, limits: Limits, egress: &[StopLeg]) -> bool {
        self.limits == limits && self.egress.as_ref() == egress
    }
}

pub(super) struct Entry {
    key: Key,
    rows: Rows,
}

impl Entry {
    fn bytes(&self) -> usize {
        let bytes = match &self.rows {
            Rows::Time(rows) => size_of_val(rows.as_ref()),
            Rows::Full(rows) => size_of_val(rows.as_ref()),
        };
        size_of_val(self.key.egress.as_ref()) + bytes
    }

    fn encode(key: &Key, b: &StopRows) -> Option<Self> {
        let budget = MAX_ENTRY.checked_sub(size_of_val(key.egress.as_ref()))?;
        let times = if key.limits.walk {
            None
        } else {
            encode(b, budget, TimeBounds::pack)
        };
        let rows = match times {
            Some(times) => Rows::Time(times),
            None => Rows::Full(encode(b, budget, |off, on| Some([pack(off)?, pack(on)?]))?),
        };
        Some(Self {
            key: key.clone(),
            rows,
        })
    }

    fn into_bounds(self: Arc<Self>) -> Bounds {
        Bounds(Storage::Shared(self))
    }

    #[inline]
    pub(super) fn row(&self, stop: usize, after_ride: bool) -> Option<[i32; 3]> {
        let state = usize::from(!after_ride);
        match &self.rows {
            Rows::Time(rows) => rows.get(stop).map(|p| p.row(state)),
            Rows::Full(rows) => rows.get(stop).map(|p| unpack(&p[state])),
        }
    }
}

#[derive(Default)]
struct Store {
    entries: VecDeque<Arc<Entry>>,
    pending: Vec<Arc<pending::Pending>>,
    bytes: usize,
}

impl Store {
    fn find(&self, limits: Limits, egress: &[StopLeg]) -> Option<Arc<Entry>> {
        self.entries
            .iter()
            .find(|e| e.key.matches(limits, egress))
            .cloned()
    }

    fn keep(&mut self, entry: Entry) -> Arc<Entry> {
        if let Some(hit) = self.find(entry.key.limits, &entry.key.egress) {
            return hit;
        }
        let bytes = entry.bytes();
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_PAYLOAD {
            let old = self
                .entries
                .pop_front()
                .expect("each entry fits the payload limit");
            self.bytes -= old.bytes();
        }
        self.bytes += bytes;
        let saved = Arc::new(entry);
        self.entries.push_back(saved.clone());
        saved
    }
}

#[derive(Default)]
pub(super) struct Destinations(Mutex<Store>);

impl Bounds {
    /// A miss on a new point does not allocate a destination entry.
    /// A hit pins the packed entry. Only accessed rows are decoded.
    pub(crate) fn for_pair(
        net: &Network,
        egress: &[StopLeg],
        repeated: bool,
        cancel: &crate::CancelToken,
    ) -> Result<Self, crate::RouteError> {
        let Some(graph) = net.graph.as_ref().filter(|_| repeated) else {
            cancel.check()?;
            return Ok(Self::new(net, egress));
        };
        graph.destinations.get_or_compute(
            Limits::from(&net.cfg),
            egress,
            net.layer.stop_ids.len(),
            cancel,
            || Self::new(net, egress),
        )
    }
}

#[cfg(test)]
mod tests;
