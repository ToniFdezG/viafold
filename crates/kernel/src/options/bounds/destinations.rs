//! Exact lower bounds for destinations reached through a repeated street
//! walk. The owning Graph fixes all services, vehicles, through links,
//! transfer distances, interpolation and walking speed.
use super::{Bounds, Network, StopLeg, INF};
use crate::options::search::Config;
use std::collections::VecDeque;
use std::mem::{size_of, size_of_val};
use std::sync::{Arc, Mutex};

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

/// The reserved value is only for missing paths. Never round a valid
/// duration down to fit, even on requests that would later exceed a cap.
fn pack(values: [i32; 3]) -> Option<Row> {
    let mut row = [u16::MAX; 3];
    for (out, x) in row.iter_mut().zip(values) {
        if x != INF {
            *out = u16::try_from(x).ok().filter(|&v| v < u16::MAX)?;
        }
    }
    Some(row)
}

fn unpack(row: &Row) -> [i32; 3] {
    row.map(|v| if v == u16::MAX { INF } else { i32::from(v) })
}

struct Entry {
    limits: Limits,
    egress: Box<[StopLeg]>,
    rows: Box<[Row]>,
}

impl Entry {
    fn bytes(&self) -> usize {
        size_of_val(self.egress.as_ref()) + size_of_val(self.rows.as_ref())
    }

    fn from_bounds(limits: Limits, egress: &[StopLeg], b: &Bounds) -> Option<Self> {
        let n = b.off.len();
        if size_of_val(egress) + 2 * n * size_of::<Row>() > MAX_ENTRY {
            return None;
        }
        let mut rows = Vec::with_capacity(n * 2);
        for &values in b.off.iter().chain(&b.on) {
            rows.push(pack(values)?);
        }
        Some(Self {
            limits,
            egress: egress.into(),
            rows: rows.into_boxed_slice(),
        })
    }

    fn restore(&self) -> Bounds {
        let (off, on) = self.rows.split_at(self.rows.len() / 2);
        Bounds {
            off: off.iter().map(unpack).collect(),
            on: on.iter().map(unpack).collect(),
        }
    }
}

#[derive(Default)]
struct Store {
    entries: VecDeque<Arc<Entry>>,
    bytes: usize,
}

impl Store {
    fn find(&self, limits: Limits, egress: &[StopLeg]) -> Option<Arc<Entry>> {
        self.entries
            .iter()
            .find(|e| e.limits == limits && &*e.egress == egress)
            .cloned()
    }

    fn keep(&mut self, entry: Entry) {
        if self.find(entry.limits, &entry.egress).is_some() {
            return;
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
        self.entries.push_back(Arc::new(entry));
    }
}

#[derive(Default)]
pub(super) struct Destinations(Mutex<Store>);

impl Bounds {
    /// A miss on a new point does not allocate a destination entry.
    /// Pack and unpack outside the lock. Races may repeat a calculation.
    pub(crate) fn for_pair(net: &Network, egress: &[StopLeg], repeated: bool) -> Self {
        let Some(graph) = net.graph.as_ref().filter(|_| repeated) else {
            return Self::new(net, egress);
        };
        let limits = Limits::from(&net.cfg);
        let store = &graph.destinations.0;
        let hit = store.lock().ok().and_then(|s| s.find(limits, egress));
        if let Some(entry) = hit {
            return entry.restore();
        }
        let bounds = Self::new(net, egress);
        if let Some(entry) = Entry::from_bounds(limits, egress, &bounds) {
            if let Ok(mut guard) = store.lock() {
                guard.keep(entry);
            }
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        max_t: 1800,
        max_rides: 3,
        board: 60,
        transfer: 90,
        walk: true,
    };
    const END: StopLeg = StopLeg {
        stop: 0,
        secs: 45,
        walk: 45,
    };

    #[test]
    fn only_exactly_representable_bounds_enter_the_store() {
        for x in [0, 1, 1800, 65_534, INF] {
            let triple = [x, 2, INF];
            assert_eq!(unpack(&pack(triple).unwrap()), triple);
        }
        for x in [-1, 65_535, 65_536, INF - 1] {
            assert!(pack([0, x, 0]).is_none());
        }
        let mut b = Bounds::none(2);
        b.off[0][1] = 65_535;
        assert!(Entry::from_bounds(LIMITS, &[END], &b).is_none());
        let b = Bounds::none(MAX_ENTRY / (2 * size_of::<Row>()));
        assert!(Entry::from_bounds(LIMITS, &[END], &b).is_none());
    }

    #[test]
    fn lookup_checks_every_limit_and_every_charged_leg() {
        let mut store = Store::default();
        let b = Bounds {
            off: vec![[345, 1, 10]],
            on: vec![[INF, INF, 80]],
        };
        let e = || Entry::from_bounds(LIMITS, &[END], &b).unwrap();
        store.keep(e());
        store.keep(e());
        assert_eq!(store.entries.len(), 1);
        let hit = store.find(LIMITS, &[END]).unwrap().restore();
        assert_eq!(hit.off, b.off);
        assert_eq!(hit.on, b.on);
        for change in [
            Limits {
                max_t: 1801,
                ..LIMITS
            },
            Limits {
                max_rides: 2,
                ..LIMITS
            },
            Limits { board: 0, ..LIMITS },
            Limits {
                transfer: 0,
                ..LIMITS
            },
            Limits {
                walk: false,
                ..LIMITS
            },
        ] {
            assert!(store.find(change, &[END]).is_none());
        }
        for alternative in [
            StopLeg { stop: 1, ..END },
            StopLeg { secs: 44, ..END },
            StopLeg { walk: 44, ..END },
        ] {
            assert!(store.find(LIMITS, &[alternative]).is_none());
        }
        assert!(store.find(LIMITS, &[END, END]).is_none());
    }

    #[test]
    fn capacity_and_payload_have_independent_limits() {
        for n in [1, 20_000] {
            let b = Bounds::none(n);
            let mut store = Store::default();
            let bytes = Entry::from_bounds(LIMITS, &[END], &b).unwrap().bytes();
            let fits = (MAX_PAYLOAD / bytes).min(MAX_ENTRIES);
            for stop in 0..=fits {
                let legs = [StopLeg {
                    stop: stop as u32,
                    ..END
                }];
                store.keep(Entry::from_bounds(LIMITS, &legs, &b).unwrap());
            }
            assert_eq!(store.entries.len(), fits);
            assert!(store.find(LIMITS, &[END]).is_none());
            assert!(store.bytes <= MAX_PAYLOAD);
        }
    }
}
