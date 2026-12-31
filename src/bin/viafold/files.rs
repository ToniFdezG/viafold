//! Opt-in local file operations. HTTP never decodes these messages.
use super::diagnostic::{CommandError, INTERRUPTED, INVALID};
use serde::Deserialize;
use std::io::{self, Read, Write};
use std::path::Path;
use viafold::{Engine, ExportSummary, TableRequest};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Local {
    Export(Job),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Job {
    file: String,
    query: TableRequest,
}

pub(super) fn decode(input: &[u8]) -> Option<Job> {
    let Local::Export(job) = serde_json::from_slice(input).ok()?;
    Some(job)
}

/// Only accept portable basenames. In particular, absolute paths and
/// directory traversal can never leave the explicitly selected folder.
pub(super) fn local(
    engine: &Engine,
    Job { file, query }: Job,
    dir: &Path,
) -> Result<ExportSummary, String> {
    if file.len() > 180
        || !file
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("expected a simple export filename".into());
    }
    engine.export(&query, dir.join(file))
}

pub(super) fn once(
    graph: &Path,
    file: &Path,
    sources: super::live::Sources,
) -> Result<(), CommandError> {
    let mut body = Vec::new();
    io::stdin()
        .lock()
        .take(super::wire::MAX_LINE + 1)
        .read_to_end(&mut body)
        .map_err(|_| INTERRUPTED)?;
    if body.len() as u64 > super::wire::MAX_LINE {
        return Err(INVALID.into());
    }
    let query = serde_json::from_slice::<TableRequest>(&body).map_err(|_| INVALID)?;
    let result = super::live::Graph::load(graph, sources)?
        .read()?
        .export(&query, file)?;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &result).map_err(|_| INTERRUPTED)?;
    writeln!(out).map_err(|_| INTERRUPTED.into())
}
