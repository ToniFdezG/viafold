//! Load only local operator-supplied paths. Readers pin one complete view.
//! Replace all configured snapshots together, always from the static base.
#[cfg(test)]
#[path = "../../../tests/support/live.rs"]
mod tests;

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use viafold::{Engine, Freshness, MAX_SNAPSHOT_BYTES};

const MAX_SOURCES: usize = 32;

#[cfg_attr(
    feature = "http",
    derive(serde::Deserialize),
    serde(deny_unknown_fields)
)]
pub(super) struct Source {
    feed: String,
    date: u32,
    file: PathBuf,
}

impl Source {
    fn read(&self, bytes: &mut Vec<u8>, limit: u64) -> Result<(), String> {
        const OPEN: &str = "cannot open GTFS-Realtime input";
        const READ: &str = "GTFS-Realtime file changed during read";
        bytes.clear();
        // Reject named pipes before opening, then check the descriptor.
        if !std::fs::metadata(&self.file).is_ok_and(|m| m.is_file()) {
            return Err(OPEN.into());
        }
        let mut file = std::fs::File::open(&self.file).map_err(|_| OPEN)?;
        let metadata = file.metadata().map_err(|_| OPEN)?;
        if !metadata.is_file() || metadata.len() > MAX_SNAPSHOT_BYTES as u64 {
            return Err("expected a regular GTFS-Realtime file of at most 32 MiB".into());
        }
        if metadata.len() > limit {
            return Err("GTFS-Realtime input exceeds the load reservation".into());
        }
        let len = metadata.len() as usize;
        bytes
            .try_reserve_exact(len)
            .map_err(|_| "cannot allocate GTFS-Realtime input")?;
        bytes.resize(len, 0);
        file.read_exact(bytes).map_err(|_| READ)?;
        if file.read(&mut [0]).map_err(|_| READ)? != 0 {
            return Err(READ.into());
        }
        Ok(())
    }
}

#[cfg(feature = "http")]
pub(super) fn local_path(folder: &Path, file: &Path) -> Result<PathBuf, String> {
    let path = file.to_str().ok_or("invalid graph input path")?;
    if path.trim().is_empty() || path.contains("://") || path.contains('\0') {
        return Err("expected a local graph input path".into());
    }
    Ok(folder.join(file))
}

#[derive(Default)]
pub(super) struct Sources {
    files: Vec<Source>,
    max_age_s: Option<u64>,
    input_limit: Option<u64>,
}

fn timestamp() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| "system clock unavailable".into())
}

impl Sources {
    #[cfg(feature = "http")]
    pub(super) fn configured(
        folder: &Path,
        mut files: Vec<Source>,
        max_age_s: Option<u64>,
        limit: u64,
    ) -> Result<Self, String> {
        if files.len() > MAX_SOURCES {
            return Err("at most 32 snapshots per graph".into());
        }
        let mut seen = std::collections::HashSet::new();
        for src in &mut files {
            if src.feed.trim().is_empty()
                || !seen.insert((&src.feed, src.date))
                || viafold::kernel::validate_date(src.date).is_err()
            {
                return Err("invalid or duplicate snapshot feed and date".into());
            }
            src.file = local_path(folder, &src.file)?;
        }
        Ok(Self {
            files,
            max_age_s,
            input_limit: Some(limit),
        })
    }

    pub(super) fn has_updates(&self) -> bool {
        !self.files.is_empty()
    }

    #[cfg(feature = "http")]
    pub(super) fn clocks(&self, active: &Engine) -> Box<[Option<u64>]> {
        // Only the configured suffix has a stable order across static graph replacements.
        let snapshots = active.snapshots();
        snapshots[snapshots.len() - self.files.len()..]
            .iter()
            .map(|s| s.timestamp_s)
            .collect()
    }

    pub(super) fn split(mut flags: &[OsString]) -> Result<(Self, Vec<OsString>), String> {
        let mut sources = Self::default();
        let mut other = Vec::new();
        while let [flag, rest @ ..] = flags {
            match flag.to_str() {
                Some("--updates") => {
                    let [feed, day, file, remaining @ ..] = rest else {
                        return Err("expected --updates FEED YYYYMMDD FILE".into());
                    };
                    let feed = feed
                        .to_str()
                        .filter(|v| !v.is_empty())
                        .ok_or("invalid feed key")?
                        .to_owned();
                    let date = day
                        .to_str()
                        .and_then(|v| v.parse().ok())
                        .ok_or("invalid snapshot date")?;
                    if sources.files.len() >= MAX_SOURCES {
                        return Err("at most 32 snapshots per process".into());
                    }
                    sources.files.push(Source {
                        feed,
                        date,
                        file: file.into(),
                    });
                    flags = remaining;
                }
                Some("--max-age-s") if sources.max_age_s.is_none() => {
                    let age = rest
                        .first()
                        .and_then(|v| v.to_str())
                        .and_then(|v| v.parse::<u64>().ok())
                        .ok_or("invalid snapshot age")?;
                    sources.max_age_s = Some(age);
                    flags = &rest[1..];
                }
                _ => {
                    let Some(value) = rest.first() else {
                        return Err("missing option value".into());
                    };
                    other.extend([flag.clone(), value.clone()]);
                    flags = &rest[1..];
                }
            }
        }
        Ok((sources, other))
    }

    pub(super) fn load(&self, base: &Arc<Engine>) -> Result<Arc<Engine>, String> {
        let mut next = Arc::clone(base);
        let now = timestamp()?;
        let check = self.max_age_s.map(|max_age_s| Freshness {
            as_of_s: now,
            max_age_s,
        });
        let mut bytes = Vec::new();
        for src in &self.files {
            src.read(&mut bytes, self.input_limit.unwrap_or(u64::MAX))?;
            next = Arc::new(next.with_realtime(&src.feed, src.date, &bytes, check)?);
        }
        self.fresh(&next)?;
        Ok(next)
    }

    // Check one source at a time so memory does not scale with the total file size.
    // On changes load all files again and publish only that fully validated batch.
    pub(super) fn unchanged(&self, active: &Engine) -> Result<bool, String> {
        let start = active
            .snapshots()
            .len()
            .checked_sub(self.files.len())
            .ok_or("snapshot list changed")?;
        let mut bytes = Vec::new();
        for (src, current) in self.files.iter().zip(&active.snapshots()[start..]) {
            src.read(&mut bytes, self.input_limit.unwrap_or(u64::MAX))?;
            if !current.matches(&bytes) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn fresh(&self, engine: &Engine) -> Result<(), String> {
        if let Some(age) = self.max_age_s {
            let time = timestamp()?;
            let updates = engine.snapshots();
            if updates.is_empty()
                || updates.iter().any(|u| {
                    u.oldest_timestamp_s
                        .and_then(|ts| time.checked_sub(ts))
                        .is_none_or(|v| v > age)
                })
            {
                return Err("expired or missing GTFS-Realtime snapshot".into());
            }
        }
        Ok(())
    }
}

pub(super) struct Graph {
    base: Arc<Engine>,
    active: RwLock<Arc<Engine>>,
    sources: Sources,
}

impl From<Engine> for Graph {
    fn from(engine: Engine) -> Self {
        let base = Arc::new(engine);
        Self {
            active: RwLock::new(base.clone()),
            base,
            sources: Sources::default(),
        }
    }
}
impl Graph {
    pub(super) fn load(
        path: &Path,
        sources: Sources,
    ) -> Result<Self, crate::diagnostic::CommandError> {
        Self::with_sources(crate::diagnostic::load(path)?, sources).map_err(Into::into)
    }

    pub(super) fn with_sources(engine: Engine, sources: Sources) -> Result<Self, String> {
        let base = Arc::new(engine);
        let active = RwLock::new(sources.load(&base)?);
        Ok(Self {
            base,
            active,
            sources,
        })
    }

    pub(super) fn has_sources(&self) -> bool {
        self.sources.has_updates()
    }

    /// A probe runs on the event loop. Never wait for publication,
    /// read update files or take ownership of a large outgoing graph.
    #[cfg(feature = "http")]
    pub(super) fn ready(&self) -> bool {
        self.active
            .try_read()
            .is_ok_and(|engine| self.sources.fresh(&engine).is_ok())
    }

    pub(super) fn read(&self) -> Result<Arc<Engine>, String> {
        let active = self
            .active
            .read()
            .map_err(|_| "snapshot unavailable")?
            .clone();
        self.sources.fresh(&active)?;
        Ok(active)
    }

    pub(super) fn refresh(&self) -> Result<Arc<Engine>, String> {
        if !self.has_sources() {
            return Err("no configured update files".into());
        }
        let previous = self
            .active
            .read()
            .map_err(|_| "snapshot unavailable")?
            .clone();
        if self.sources.unchanged(&previous)? {
            return self.read();
        }
        let next = self.sources.load(&self.base)?;
        let mut active = self.active.write().map_err(|_| "snapshot unavailable")?;
        if !Arc::ptr_eq(&previous, &active) {
            return Err("a newer refresh has already completed".into());
        }
        if active
            .snapshots()
            .iter()
            .zip(next.snapshots())
            .any(|(a, b)| a.timestamp_s > b.timestamp_s)
        {
            return Err("refusing an older GTFS-Realtime snapshot".into());
        }
        *active = next.clone();
        Ok(next)
    }
}
