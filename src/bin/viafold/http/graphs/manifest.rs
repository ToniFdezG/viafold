//! Parse the operator's bounded manifest once, without opening any graphs.
//! Only the identifier map is used on the HTTP event loop.
use super::{Config, Group, Key};
use crate::live::{Source, Sources};
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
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
    #[serde(default, deserialize_with = "Limits::read")]
    admission: Option<Limits>,
    #[serde(default)]
    updates: Vec<Source>,
    max_age_s: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    workers: usize,
    max_queued: usize,
}

impl Limits {
    // Omitting a limit inherits the server policy. An explicit null must
    // never turn a configured limit off. Require named fields, not a tuple.
    fn read<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Self>, D::Error> {
        struct Object;

        impl<'de> Visitor<'de> for Object {
            type Value = Limits;

            fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.write_str("a graph admission object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Limits, A::Error> {
                Limits::deserialize(MapAccessDeserializer::new(map))
            }
        }

        input.deserialize_map(Object).map(Some)
    }

    fn build(self, index: usize, config: &Config) -> Result<Group, String> {
        if !(1..=config.workers).contains(&self.workers)
            || self.max_queued > config.queue.map_or(0, |queue| queue.capacity)
        {
            return Err("graph admission limits must fit the server workers and queue".into());
        }
        Ok(Group::new(index, self.workers, self.max_queued))
    }
}

pub(super) struct Profile {
    pub(super) file: PathBuf,
    pub(super) admission: Option<Group>,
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
    pub(super) fn read(path: &Path, buffers: u64, config: &Config) -> Result<Self, String> {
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
        Self::parse(&bytes, path.parent().ok_or(ERROR)?, buffers, config)
    }

    fn parse(bytes: &[u8], folder: &Path, buffers: u64, config: &Config) -> Result<Self, String> {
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
            let admission = graph
                .admission
                .map(|limits| limits.build(specs.len(), config))
                .transpose()?;
            specs.push(Profile {
                admission,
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
