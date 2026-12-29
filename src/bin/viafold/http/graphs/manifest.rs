//! Parse the operator's bounded manifest once, without opening any graphs.
//! Only the identifier map is used on the HTTP event loop.
use super::Key;
use crate::live::{Source, Sources};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "tests/manifest.rs"]
mod tests;

const MAX_PLAN_BYTES: usize = 1 << 20;
const MAX_GRAPHS: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    memory_bytes: u64,
    graphs: Vec<Network>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    id: String,
    file: PathBuf,
    resident_bytes: u64,
    load_bytes: u64,
    query_bytes: u64,
    #[serde(default)]
    updates: Vec<Source>,
    max_age_s: Option<u64>,
}

pub(super) struct Profile {
    pub(super) file: PathBuf,
    pub(super) resident: u64,
    pub(super) load: u64,
    pub(super) query: u64,
    pub(super) sources: Sources,
}

pub(super) struct Plan {
    pub(super) lookup: HashMap<String, Key>,
    pub(super) specs: Vec<Profile>,
    pub(super) bytes: u64,
}

pub(in crate::http) fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

impl Plan {
    pub(super) fn read(path: &Path, buffers: u64) -> Result<Self, String> {
        const ERROR: &str = "cannot read graph manifest";
        if !fs::metadata(path).is_ok_and(|m| m.is_file()) {
            return Err(ERROR.into());
        }
        let file = fs::File::open(path).map_err(|_| ERROR)?;
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_PLAN_BYTES as u64)
        {
            return Err("expected a regular graph manifest of at most 1 MiB".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_PLAN_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ERROR)?;
        Self::parse(&bytes, path.parent().ok_or(ERROR)?, buffers)
    }

    fn parse(bytes: &[u8], folder: &Path, buffers: u64) -> Result<Self, String> {
        if bytes.len() > MAX_PLAN_BYTES {
            return Err("graph manifest exceeds 1 MiB".into());
        }
        let manifest: Manifest =
            serde_json::from_slice(bytes).map_err(|_| "invalid graph manifest")?;
        if !(1..=MAX_GRAPHS).contains(&manifest.graphs.len()) {
            return Err("expected 1 to 1024 configured graphs".into());
        }
        let capacity = manifest
            .memory_bytes
            .checked_sub(buffers)
            .ok_or("graph memory budget cannot cover HTTP buffers")?;
        let mut lookup = HashMap::new();
        let mut specs = Vec::new();
        for graph in manifest.graphs {
            if !valid_id(&graph.id) || lookup.insert(graph.id, Key(specs.len())).is_some() {
                return Err("invalid or duplicate graph ID".into());
            }
            let (resident, load, query) =
                (graph.resident_bytes, graph.load_bytes, graph.query_bytes);
            if [resident, load, query].contains(&0)
                || resident
                    .checked_add(load)
                    .and_then(|n| n.checked_add(query))
                    .is_none_or(|n| n > capacity)
            {
                return Err(
                    "each graph needs positive byte reservations that fit one cold request".into(),
                );
            }
            let file = crate::live::local_path(folder, &graph.file)?;
            let sources = Sources::configured(folder, graph.updates, graph.max_age_s, load)?;
            specs.push(Profile {
                file,
                resident,
                load,
                query,
                sources,
            });
        }
        Ok(Self {
            lookup,
            specs,
            bytes: capacity,
        })
    }
}
