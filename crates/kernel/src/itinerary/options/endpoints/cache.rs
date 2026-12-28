//! Directed street paths on one immutable network. The selected service
//! and station allowances are applied after lookup. Vehicles, clocks,
//! fares and complete itineraries are never stored here.
use super::{Mode, Router, Split, StopLeg, StopPaths};
use crate::street::p2p::Trace;
use std::collections::VecDeque;
use std::mem::size_of_val;
use std::sync::{Arc, Mutex};

const MAX_ENTRIES: usize = 256;
const STARTUP: usize = 256 * 1024;
const MAX_PAYLOAD: usize = 2 * 1024 * 1024;
const MAX_ENTRY: usize = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    split: Split,
    walk: u32,
    stairs: u64,
    rate: crate::transit::station::Rate,
    turns: bool,
    reverse: bool,
    exclusive_limit: i32,
}

impl Key {
    fn new(split: Split, walk: &Router) -> Self {
        Self {
            split,
            walk: walk.req.walk.to_bits(),
            stairs: walk.req.stairs_time_factor.to_bits(),
            rate: walk.req.rate,
            turns: walk.req.walk_intersections,
            reverse: walk.reverse,
            exclusive_limit: walk.time_limit,
        }
    }
}

struct Entry {
    trace: Arc<Trace>,
    legs: Box<[StopLeg]>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.trace.payload() + size_of_val(self.legs.as_ref())
    }
}

#[derive(Default)]
struct Store {
    entries: VecDeque<(Key, Arc<Entry>)>,
    recent: VecDeque<Key>,
    bytes: usize,
}

impl Store {
    fn find(&self, key: Key) -> Option<Arc<Entry>> {
        self.entries
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| Arc::clone(e))
    }

    /// One-off points in long streams should not displace a repeated walk.
    /// After startup, require a second observation in the last 256 misses.
    fn admit(&mut self, key: Key) -> bool {
        if self.bytes < STARTUP && self.entries.len() < MAX_ENTRIES {
            return true;
        }
        let seen = self.recent.contains(&key);
        if self.recent.len() == MAX_ENTRIES {
            self.recent.pop_front();
        }
        self.recent.push_back(key);
        seen
    }

    fn keep(&mut self, key: Key, entry: Entry) {
        let bytes = entry.bytes();
        if bytes > MAX_ENTRY || self.find(key).is_some() {
            return;
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_PAYLOAD {
            let (_, old) = self
                .entries
                .pop_front()
                .expect("a single entry always fits");
            self.bytes -= old.bytes();
        }
        self.bytes += bytes;
        self.entries.push_back((key, Arc::new(entry)));
    }
}

#[derive(Clone, Default)]
pub(crate) struct Walks(Arc<Mutex<Store>>);

impl StopPaths<'_, '_> {
    pub(super) fn restore(self, split: Option<Split>, walk: &mut Router) -> Option<Vec<StopLeg>> {
        if walk.mode != Mode::Walk {
            return None;
        }
        let key = Key::new(split?, walk);
        let hit = self.walks?.0.lock().ok()?.find(key)?;
        hit.trace.restore(walk, key.split);
        Some(hit.legs.to_vec())
    }

    pub(super) fn remember(self, walk: &Router, legs: &[StopLeg]) {
        let (Some(cache), Some(split)) = (self.walks, walk.origin_split) else {
            return;
        };
        if walk.mode != Mode::Walk || self.p.cancel.is_cancelled() {
            return;
        }
        let Some(budget) = MAX_ENTRY.checked_sub(size_of_val(legs)) else {
            return;
        };
        let key = Key::new(split, walk);
        if !cache.0.lock().is_ok_and(|mut store| store.admit(key)) {
            return;
        }
        let vertices = legs
            .iter()
            .map(|leg| self.layer.stop_vertex[leg.stop as usize]);
        let Some(trace) = Trace::capture(walk, vertices, budget) else {
            return;
        };
        let entry = Entry {
            trace: Arc::new(trace),
            legs: legs.into(),
        };
        if let Ok(mut store) = cache.0.lock() {
            if !self.p.cancel.is_cancelled() {
                store.keep(key, entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    fn key(i: usize) -> Key {
        Key {
            split: Split {
                edge: 2 * i as u32,
                vertex0: 0,
                vertex1: 1,
                distance0_mm: 100,
                distance1_mm: 200,
                distance_to_edge_mm: 0,
                seg: 0,
                fixed_lat: 0,
                fixed_lon: 0,
            },
            walk: 1_f32.to_bits(),
            stairs: 1_f64.to_bits(),
            rate: crate::transit::station::Rate::per_step(1000),
            turns: false,
            reverse: false,
            exclusive_limit: 601,
        }
    }

    fn entry(count: usize) -> Entry {
        Entry {
            trace: Arc::default(),
            legs: vec![
                StopLeg {
                    stop: 0,
                    secs: 1,
                    walk: 1
                };
                count
            ]
            .into_boxed_slice(),
        }
    }

    #[test]
    fn one_off_points_do_not_keep_replacing_popular_walks() {
        let mut store = Store::default();
        assert!(store.admit(key(0)));
        for i in 0..MAX_ENTRIES {
            store.keep(key(i), entry(1));
        }
        for i in MAX_ENTRIES..2 * MAX_ENTRIES {
            assert!(!store.admit(key(i)));
        }
        assert!(store.admit(key(MAX_ENTRIES)));
        assert!(store.admit(key(MAX_ENTRIES + 1)));
        assert_eq!(store.recent.len(), MAX_ENTRIES);
        assert!(store.find(key(0)).is_some());
    }

    #[test]
    fn bounded_fifo_keeps_live_readers_valid_across_replacement() {
        let mut store = Store::default();
        for i in 0..MAX_ENTRIES {
            store.keep(key(i), entry(1));
        }
        let reader = store.find(key(0)).unwrap();
        store.keep(key(0), entry(2));
        assert_eq!(store.bytes, MAX_ENTRIES * size_of::<StopLeg>());
        assert!(Arc::ptr_eq(&reader, &store.find(key(0)).unwrap()));
        store.keep(key(MAX_ENTRIES), entry(1));
        assert!(store.find(key(0)).is_none());
        assert_eq!(reader.legs.len(), 1);
        assert!(store.find(key(1)).is_some());
        assert_eq!(store.entries.len(), MAX_ENTRIES);
    }

    #[test]
    fn reject_oversize_payloads_and_evict_by_bytes_independently_of_count() {
        let mut store = Store::default();
        let size = MAX_ENTRY / size_of::<StopLeg>();
        let fits = MAX_PAYLOAD / (size * size_of::<StopLeg>());
        for i in 0..fits {
            store.keep(key(i), entry(size));
        }
        store.keep(key(fits), entry(size + 1));
        assert!(store.find(key(0)).is_some());
        assert!(store.find(key(fits)).is_none());
        store.keep(key(fits), entry(size));
        assert!(store.find(key(0)).is_none());
        assert!(store.find(key(fits)).is_some());
        assert_eq!(store.entries.len(), fits);
        assert_eq!(store.bytes, fits * size * size_of::<StopLeg>());
        assert!(store.bytes <= MAX_PAYLOAD);
    }
}
