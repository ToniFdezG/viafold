//! Open and decode on admitted workers. Keep the last complete revision
//! readable until both the graph and its configured updates are valid.
use super::{Directory, Failure, Key, Layers, Outcome, Revision, memory::Charge};
use crate::diagnostic;
use std::sync::Arc;
use viafold::{Engine, kernel::GraphFile};

impl Directory {
    fn file(&self, key: Key) -> Result<GraphFile, Failure> {
        let profile = &self.specs[key.0];
        GraphFile::open(&profile.file, profile.resident)
            .map_err(|e| Failure::Open(diagnostic::graph(e)))
    }

    pub(super) fn load(&self, key: Key, charge: Charge) -> Outcome {
        self.decode(key, self.file(key)?, None, charge)
    }

    fn decode(
        &self,
        key: Key,
        file: GraphFile,
        reuse: Option<Arc<Engine>>,
        mut charge: Charge,
    ) -> Outcome {
        let profile = &self.specs[key.0];
        let identity = file.revision();
        let base = match reuse {
            Some(base) => base,
            None => {
                let net = file
                    .load()
                    .map_err(|e| Failure::Open(diagnostic::graph(e)))?;
                Arc::new(
                    Engine::new(net)
                        .map_err(|_| Failure::Open(diagnostic::UNREADABLE))?
                        .with_routing_budget(&self.budget),
                )
            }
        };
        let active = profile
            .sources
            .load(&base)
            .map_err(|_| Failure::Unavailable)?;
        charge.retain(profile.resident);
        Ok(Arc::new(Revision {
            layers: Layers {
                file: identity,
                base,
                active,
            },
            charge,
        }))
    }

    pub(in crate::http) fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        (0..self.specs.len()).map(Key)
    }

    /// The periodic worker visits only resident graphs. It does not update
    /// recency. A concurrent caller never waits for a refresh to finish.
    pub(in crate::http) fn refresh(&self, key: Key) -> Result<bool, Failure> {
        let previous = {
            let state = self.state.lock().map_err(|_| Failure::Unavailable)?;
            state.slots[key.0].current.clone()
        };
        let Some(previous) = previous else {
            return Ok(false);
        };
        let profile = &self.specs[key.0];
        let file = self.file(key)?;
        let reuse = if file.revision() == previous.layers.file {
            if !profile.sources.has_updates() {
                return Ok(false);
            }
            // Never evict another network just to compare input bytes.
            let _probe = self.refresh_space(key, profile.load, false)?;
            if profile
                .sources
                .unchanged(&previous.layers.active)
                .map_err(|_| Failure::Unavailable)?
            {
                return Ok(false);
            }
            Some(previous.layers.base.clone())
        } else {
            None
        };
        let charge = self.refresh_space(key, profile.resident + profile.load, true)?;
        let next = self.decode(key, file, reuse, charge)?;
        let mut state = self.state.lock().map_err(|_| Failure::Unavailable)?;
        let slot = &mut state.slots[key.0];
        if !slot
            .current
            .as_ref()
            .is_some_and(|view| Arc::ptr_eq(view, &previous))
        {
            return Err(Failure::Unavailable);
        }
        slot.install(profile, &next)?;
        Ok(true)
    }

    fn refresh_space(&self, key: Key, bytes: u64, evict: bool) -> Result<Charge, Failure> {
        let mut retired = Vec::new();
        let mut state = self.state.lock().map_err(|_| Failure::Unavailable)?;
        if !evict && state.memory.available() < bytes {
            return Err(Failure::Capacity);
        }
        let mut charge = state.reserve(key, bytes, &mut retired)?;
        drop(state);
        drop(retired);
        charge.retain(bytes);
        Ok(charge)
    }
}
