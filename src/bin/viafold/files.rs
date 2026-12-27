//! Opt-in local file operations. HTTP never decodes these messages.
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
struct Job {
    file: String,
    query: TableRequest,
}

/// Only accept portable basenames. In particular, absolute paths and
/// directory traversal can never leave the explicitly selected folder.
pub(super) fn local(engine: &Engine, input: &[u8], dir: &Path) -> Result<ExportSummary, String> {
    let Local::Export(Job { file, query }) =
        serde_json::from_slice(input).map_err(|_| "invalid request or unknown field")?;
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

pub(super) fn once(graph: &Path, file: &Path, sources: super::live::Sources) -> Result<(), String> {
    let mut body = Vec::new();
    io::stdin()
        .lock()
        .take(super::wire::MAX_LINE + 1)
        .read_to_end(&mut body)
        .map_err(|_| "failed to read table request")?;
    if body.len() as u64 > super::wire::MAX_LINE {
        return Err("request exceeds 1 MiB".into());
    }
    let query = serde_json::from_slice::<TableRequest>(&body)
        .map_err(|_| "expected one matrix or accessibility request")?;
    let result = super::live::Graph::load(graph, sources)?
        .read()?
        .export(&query, file)?;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &result).map_err(|e| e.to_string())?;
    writeln!(out).map_err(|e| e.to_string())
}
