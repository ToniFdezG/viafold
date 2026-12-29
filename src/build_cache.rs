//! Explicit reuse of a single base graph at a caller-owned path.
mod identity;
mod slot;
#[cfg(test)]
mod tests;

use crate::{
    Engine,
    kernel::{self, BuildInputs, BuildOptions, Network},
};
use identity::Identity;
use serde::Serialize;
use slot::Slot;
use std::path::Path;

/// Result of [Engine::build_cached]. Only a hit avoids the importer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildStatus {
    /// There was no graph at the selected path.
    Created,
    /// The saved graph and ordered import both passed verification.
    Reused,
    /// The new import replaced an older managed graph at the same path.
    Rebuilt,
}

fn io(error: std::io::Error) -> String {
    format!("graph cache: {error}")
}

impl Engine {
    /// Open or create a reusable base graph from a trusted source directory.
    ///
    /// One target holds one graph. Reuse requires the exact input bytes,
    /// file names, import order, options, engine version and graph format.
    /// A mismatch rebuilds from source and replaces only a managed graph.
    /// A damaged, ordinary or derived graph is an error. Use a new path or
    /// move it aside explicitly. Plain [Self::build] never consults a cache.
    ///
    /// Keep the sources stable and the output directory private. Writers
    /// for the same path wait on a sibling file lock. The file stays in
    /// place between calls. Use a local filesystem with locks, atomic rename
    /// and same-directory hard links. Do not mix other writers at this path.
    pub fn build_cached(
        dir: impl AsRef<Path>,
        target: impl AsRef<Path>,
        options: &BuildOptions,
    ) -> Result<(Self, BuildStatus), String> {
        let dir = dir.as_ref();
        let target = target.as_ref();
        if target
            .extension()
            .is_some_and(|s| ["pbf", "zip", "tif", "tiff", "prj"].iter().any(|e| s == *e))
        {
            return Err("keep the cache separate from import files".into());
        }
        let slot = Slot::lock(target).map_err(io)?;
        let inputs = identity::Sources::open(dir, options)?;
        let previous = if slot.exists() {
            let old = Self::load(target)?;
            let Some(saved) = old
                .network
                .note(BuildInputs::CACHE_NOTE)
                .filter(|s| Identity::known(s))
            else {
                return Err("existing graph is not managed by the import cache".into());
            };
            if old.network.graph_format() != Network::CURRENT_FORMAT
                || !old.snapshots.is_empty()
                || !kernel::transit_scenario_summary(&old.network).is_empty()
            {
                return Err("expected a current base graph in the import cache".into());
            }
            let expected = inputs.digest()?;
            if saved == expected {
                if old.network.access_profile() != options.profile {
                    return Err("saved graph profile disagrees with its import".into());
                }
                inputs.verify()?;
                slot.verify().map_err(io)?;
                return Ok((old, BuildStatus::Reused));
            }
            // Drop this entire network before allocating its replacement.
            Some(expected)
        } else {
            None
        };

        let mut observed = Identity::new(&inputs.spec);
        let mut net = inputs
            .spec
            .build_observed(|p, b| observed.observe(p, b))
            .map_err(|e| e.to_string())?;
        let key = observed.finish();
        let expected = match previous {
            Some(found) => found,
            None => inputs.digest()?,
        };
        if key != expected {
            return Err(identity::CHANGED.into());
        }
        net.set_note(BuildInputs::CACHE_NOTE, &key);
        let engine = Self::new(net)?;
        inputs.verify()?;
        slot.verify().map_err(io)?;
        if slot.exists() {
            engine.save(target)?;
            Ok((engine, BuildStatus::Rebuilt))
        } else {
            engine.save_new(target)?;
            Ok((engine, BuildStatus::Created))
        }
    }
}
