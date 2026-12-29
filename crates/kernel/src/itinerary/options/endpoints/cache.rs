//! Directed street paths on one immutable network. The selected service
//! and station allowances are applied after lookup. Vehicles, clocks,
//! fares and complete itineraries are never stored here.
use super::{Mode, Router, Split, StopLeg, StopPaths};
use crate::itinerary::transfer_paths::{TransferPaths, Verified};
use crate::street::p2p::{Req, Trace};
use std::collections::VecDeque;
use std::mem::size_of_val;
use std::sync::{Arc, Mutex};

const MAX_ENTRIES: usize = 256;
const STARTUP: usize = 256 * 1024;
const MAX_PAYLOAD: usize = 2 * 1024 * 1024;
const MAX_ENTRY: usize = 128 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    Endpoint {
        split: Split,
        reverse: bool,
        exclusive_limit: i32,
    },
    // The transfer search always uses the same fixed distance budget.
    Transfer(u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    path: Path,
    walk: u32,
    stairs: u64,
    rate: crate::transit::station::Rate,
    turns: bool,
}

impl Key {
    fn new(path: Path, req: Req) -> Self {
        Self {
            path,
            walk: req.walk.to_bits(),
            stairs: req.stairs_time_factor.to_bits(),
            rate: req.rate,
            turns: req.walk_intersections,
        }
    }

    fn endpoint(split: Split, walk: &Router) -> Self {
        Self::new(
            Path::Endpoint {
                split,
                reverse: walk.reverse,
                exclusive_limit: walk.time_limit,
            },
            walk.req,
        )
    }
}

#[derive(Clone)]
enum Saved {
    Endpoint(Arc<Entry>),
    Transfer(Arc<Verified>),
}

impl Saved {
    fn bytes(&self) -> usize {
        match self {
            Self::Endpoint(e) => e.trace.payload() + size_of_val(e.legs.as_ref()),
            Self::Transfer(t) => t.bytes(),
        }
    }
}

struct Entry {
    trace: Arc<Trace>,
    legs: Box<[StopLeg]>,
}

#[derive(Default)]
struct Store {
    entries: VecDeque<(Key, Saved)>,
    recent: VecDeque<Key>,
    bytes: usize,
}

impl Store {
    fn find(&self, key: Key) -> Option<Saved> {
        self.entries
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| e.clone())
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

    fn keep(&mut self, key: Key, entry: Saved) {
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
        self.entries.push_back((key, entry));
    }
}

#[derive(Clone, Default)]
pub(crate) struct Walks(Arc<Mutex<Store>>);

impl Walks {
    /// Verify a directed stop pair against the immutable street graph.
    /// Keep raw time only. The caller adds stop allowances on each probe.
    pub(in crate::itinerary::options) fn transfer(
        cache: Option<&Self>,
        planner: &super::Planner,
        stops: (u32, u32),
        traces: Option<&mut TransferPaths>,
    ) -> i32 {
        let p = planner.p;
        let key = Key::new(Path::Transfer(stops.0, stops.1), p.req());
        let cache = cache.filter(|_| !p.osm_link_ids);
        let admit = if let Some(mut store) = cache.and_then(|c| c.0.lock().ok()) {
            if let Some(Saved::Transfer(hit)) = store.find(key) {
                let time = hit.seconds;
                if let Some(paths) = traces {
                    paths.remember(hit);
                }
                return time;
            }
            store.admit(key)
        } else {
            false
        };
        // Never hold the store lock across a street search or a drawing.
        let Some((r, last)) = planner.transfer_path(stops.0, stops.1) else {
            return i32::MAX;
        };
        let time = r.states[last as usize].dur;
        if p.cancel.is_cancelled() || (!admit && traces.as_ref().is_none_or(|t| t.full())) {
            return time;
        }
        if let Some(saved) = Verified::capture(stops, &r, last) {
            if let Some(paths) = traces {
                paths.remember(Arc::clone(&saved));
            }
            if let Some(mut store) = cache.filter(|_| admit).and_then(|c| c.0.lock().ok()) {
                if !p.cancel.is_cancelled() {
                    store.keep(key, Saved::Transfer(saved));
                }
            }
        }
        time
    }
}

impl StopPaths<'_, '_> {
    pub(super) fn restore(self, split: Option<Split>, walk: &mut Router) -> Option<Vec<StopLeg>> {
        if walk.mode != Mode::Walk {
            return None;
        }
        let split = split?;
        let key = Key::endpoint(split, walk);
        let Saved::Endpoint(hit) = self.walks?.0.lock().ok()?.find(key)? else {
            return None;
        };
        hit.trace.restore(walk, split);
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
        let key = Key::endpoint(split, walk);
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
                store.keep(key, Saved::Endpoint(Arc::new(entry)));
            }
        }
    }
}

#[cfg(test)]
mod tests;
