//! A fixed, operator-owned directory of independent graphs. Requests
//! select an index before admission and pin an immutable view on a worker.
mod flight;
mod manifest;
mod memory;
mod refresh;
#[cfg(test)]
mod tests;

use super::{Config, admission::Group, output, wire};
use flight::{Flight, Loader};
use manifest::{Plan, Profile};
use memory::{Charge, Memory};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use viafold::{Engine, RoutingBudget, kernel::GraphRevision};

pub(super) use manifest::valid_id;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Key(usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Failure {
    Open(crate::diagnostic::Advice),
    Capacity,
    Unavailable,
    Closed,
}

pub(super) struct Directory {
    lookup: HashMap<String, Key>,
    specs: Vec<Profile>,
    budget: RoutingBudget,
    state: Mutex<State>,
}

struct State {
    memory: Memory,
    slots: Vec<Slot>,
    sequence: u64,
}

#[derive(Default)]
struct Slot {
    current: Option<Arc<Revision>>,
    loading: Option<Arc<Flight>>,
    // Configured source order is fixed, even across eviction and reload.
    clocks: Box<[Option<u64>]>,
    touched: u64,
}

struct Layers {
    file: GraphRevision,
    base: Arc<Engine>,
    active: Arc<Engine>,
}

struct Revision {
    layers: Layers,
    charge: Charge,
}

type Outcome = Result<Arc<Revision>, Failure>;

/// Never give a caller an independently cloneable engine reference.
pub(super) struct Lease {
    revision: Arc<Revision>,
    _scratch: Charge,
}

impl Lease {
    pub(super) fn engine(&self) -> &Engine {
        &self.revision.layers.active
    }
}

enum Access<'a> {
    Hit(Arc<Revision>),
    Join(Arc<Flight>),
    Load(Loader<'a>, Charge),
}

impl Directory {
    pub(super) fn open(path: &Path, config: &Config) -> Result<Self, String> {
        // Raw and coalesced uploads, writer and pending chunk per worker.
        // Queued chunks can outlive the worker, so count them per socket.
        let buffers = config.workers as u64 * (2 * wire::MAX_LINE + 2 * output::CHUNK as u64)
            + u64::from(config.transport.connections) * output::QUEUED_BYTES as u64;
        let plan = Plan::read(path, buffers, config)?;
        let budget = RoutingBudget::new(config.workers, config.total_threads())?;
        Ok(Self::new(plan, budget))
    }

    fn new(plan: Plan, budget: RoutingBudget) -> Self {
        let slots = (0..plan.specs.len()).map(|_| Slot::default()).collect();
        Self {
            lookup: plan.lookup,
            specs: plan.specs,
            budget,
            state: Mutex::new(State {
                slots,
                memory: Memory::new(plan.bytes),
                sequence: 0,
            }),
        }
    }

    pub(super) fn key(&self, id: &str) -> Option<Key> {
        self.lookup.get(id).copied()
    }

    pub(super) fn group(&self, key: Key) -> Option<&Group> {
        self.specs[key.0].admission.as_ref()
    }

    /// Probe without loading a graph, changing recency or retaining a view.
    pub(super) fn ready(&self, key: Key) -> bool {
        self.state.try_lock().is_ok_and(|state| {
            state.slots[key.0]
                .current
                .as_ref()
                .is_some_and(|view| self.specs[key.0].sources.fresh(&view.layers.active).is_ok())
        })
    }

    pub(super) fn read(&self, key: Key, closed: impl Fn() -> bool) -> Result<Lease, Failure> {
        if closed() {
            return Err(Failure::Closed);
        }
        let (access, scratch) = self.admit(key)?;
        let revision = match access {
            Access::Hit(view) => view,
            Access::Join(flight) => flight.wait(&closed)?,
            Access::Load(loader, charge) => loader.run(charge)?,
        };
        if closed() {
            return Err(Failure::Closed);
        }
        self.specs[key.0]
            .sources
            .fresh(&revision.layers.active)
            .map_err(|_| Failure::Unavailable)?;
        Ok(Lease {
            revision,
            _scratch: scratch,
        })
    }

    fn admit(&self, key: Key) -> Result<(Access<'_>, Charge), Failure> {
        let profile = &self.specs[key.0];
        let mut retired = Vec::new();
        let mut state = self.state.lock().map_err(|_| Failure::Unavailable)?;
        let slot = &state.slots[key.0];
        // The first reader must reserve its cold load and query together.
        // Followers cannot consume the bytes needed to finish that load.
        let cold = slot.current.is_none() && slot.loading.is_none();
        let bytes = if cold {
            profile.query + profile.resident + profile.load
        } else {
            profile.query
        };
        let mut grant = state.reserve(key, bytes, &mut retired)?;
        state.sequence = state.sequence.saturating_add(1);
        let touched = state.sequence;
        let slot = &mut state.slots[key.0];
        slot.touched = touched;
        let access = if let Some(view) = &slot.current {
            Access::Hit(view.clone())
        } else if let Some(flight) = &slot.loading {
            Access::Join(flight.clone())
        } else {
            let flight = Arc::new(Flight::default());
            slot.loading = Some(flight.clone());
            Access::Load(
                Loader::start(self, key, flight),
                grant.split(profile.resident + profile.load),
            )
        };
        drop(state);
        drop(retired);
        grant.retain(profile.query);
        Ok((access, grant))
    }

    fn complete(&self, key: Key, outcome: Outcome) -> Outcome {
        let mut state = self.state.lock().map_err(|_| Failure::Unavailable)?;
        let slot = &mut state.slots[key.0];
        slot.loading = None;
        if let Ok(revision) = &outcome {
            slot.install(&self.specs[key.0], revision)?;
        }
        outcome
    }
}

impl State {
    fn reserve(
        &mut self,
        key: Key,
        bytes: u64,
        retired: &mut Vec<Layers>,
    ) -> Result<Charge, Failure> {
        self.memory.reserve(&mut self.slots, key, bytes, retired)
    }
}

impl Slot {
    fn install(&mut self, profile: &Profile, next: &Arc<Revision>) -> Result<(), Failure> {
        let clocks = profile.sources.clocks(&next.layers.active);
        if self
            .clocks
            .iter()
            .zip(clocks.iter())
            .any(|(old, new)| old > new)
        {
            return Err(Failure::Unavailable);
        }
        self.clocks = clocks;
        self.current = Some(next.clone());
        Ok(())
    }
}
