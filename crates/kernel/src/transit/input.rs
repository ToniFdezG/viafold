// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Select and visit imports in the same order used to build the graph.

use super::{build, gtfs_files_in_dir, layer};
use crate::{BuildOptions, NetworkError};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

/// A fixed ordered list of trusted inputs for one network import.
///
/// File contents are read at build time. Keep the sources stable for the
/// duration of the build. Inspect [paths](Self::paths) in import order to
/// compare source identities. A change to this order can affect route ties.
#[derive(Clone, Debug)]
pub struct BuildInputs {
    map: PathBuf,
    raster: Option<PathBuf>,
    feeds: Vec<PathBuf>,
    options: BuildOptions,
}

impl BuildInputs {
    /// Reserved identity of a reusable, unmodified base graph. Derived
    /// graphs drop this note even when all other notes are preserved.
    pub const CACHE_NOTE: &'static str = "viafold.build.sha256";

    /// Select the same files and options as [build_from_dir](crate::build_from_dir).
    pub fn from_dir(dir: impl AsRef<Path>, opts: &BuildOptions) -> Result<Self, NetworkError> {
        let dir = dir.as_ref();
        let io = |e: std::io::Error| {
            NetworkError::io(std::io::Error::new(
                e.kind(),
                format!("{}: {e}", dir.display()),
            ))
        };
        let mut map = None;
        let mut rasters = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(io)? {
            let entry = entry.map_err(io)?;
            let name = entry.file_name();
            if layer::has_suffix(&name, ".pbf") {
                map = Some(entry.path());
            }
            if layer::has_suffix(&name, ".tif") || layer::has_suffix(&name, ".tiff") {
                rasters.push(entry.path());
            }
        }
        let map = map.ok_or_else(|| NetworkError::no_pbf(dir))?;
        let raster = if opts.elevation == crate::Elevation::None {
            None
        } else {
            raster_in_dir(dir, rasters)?
        };
        let feeds = gtfs_files_in_dir(dir).map_err(io)?;
        Ok(Self {
            map,
            raster,
            feeds,
            options: opts.clone(),
        })
    }

    /// The map, optional active raster and feeds in directory order.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.map.as_path())
            .chain(self.raster.as_deref())
            .chain(self.feeds.iter().map(PathBuf::as_path))
    }

    /// Import identity independent of source paths and contents.
    /// Include these bytes with the ordered names and payloads when
    /// computing a cache key. The encoding is internal to this version.
    pub fn import_parameters(&self) -> [u8; 20] {
        // Update the import revision if new behavior can change a graph
        // without changing its storage format. Every option is explicit.
        const REVISION: u32 = 1;
        let BuildOptions {
            profile,
            pedestrian_boundaries,
            n_threads,
            ignore_gtfs_errors,
            elevation,
        } = self.options;
        let mut info = [0; 20];
        info[..4].copy_from_slice(&crate::Network::CURRENT_FORMAT.to_le_bytes());
        info[4..8].copy_from_slice(&REVISION.to_le_bytes());
        info[8..16].copy_from_slice(&(n_threads as u64).to_le_bytes());
        info[16] = profile as u8;
        info[17] = u8::from(pedestrian_boundaries);
        info[18] = u8::from(ignore_gtfs_errors);
        info[19] = match elevation {
            crate::Elevation::None => 0,
            crate::Elevation::Tobler => 1,
            crate::Elevation::Minetti => 2,
        };
        info
    }

    /// Build while visiting the exact bytes supplied to each parser, once
    /// per file in [paths](Self::paths) order. The map is released before
    /// the first feed is read. At most one feed archive is live at a time.
    pub fn build_observed(
        &self,
        mut observe: impl FnMut(&Path, &[u8]),
    ) -> Result<crate::Network, NetworkError> {
        let bytes = std::fs::read(&self.map).map_err(|e| {
            use crate::osm::pbf::PbfError;
            NetworkError::osm(PbfError::InFile {
                path: self.map.clone(),
                error: Box::new(PbfError::Io(e)),
            })
        })?;
        observe(&self.map, &bytes);
        let raster = match &self.raster {
            None => None,
            Some(path) => {
                let bytes = std::fs::read(path).map_err(|e| {
                    NetworkError::io(std::io::Error::new(
                        e.kind(),
                        format!("{}: {e}", path.display()),
                    ))
                })?;
                observe(path, &bytes);
                Some((path.clone(), Cow::Owned(bytes)))
            }
        };
        let (street, layer) = build(
            &self.map,
            Cow::Owned(bytes),
            raster,
            &self.options,
            move || {
                Ok(self.feeds.iter().map(move |p| {
                    let (name, bytes) = layer::read_feed_file(p)?;
                    observe(&name, &bytes);
                    Ok((name, bytes))
                }))
            },
        )?;
        Ok(crate::Network::new(street, layer))
    }
}

/// The elevation raster of a data directory, read, from the files whose
/// names end in `.tif` or `.tiff` (in lower case): none, or exactly one
/// `.tif` file. Which of several rasters would be read depends on the
/// order the file system lists them in, so more than one is an error; and
/// for a `.tiff` file R5 looks for the same name ending in `.tif` and
/// fails, which is an error here too, as is a `.prj` file of the same
/// name (see below).
fn raster_in_dir(dir: &Path, mut rasters: Vec<PathBuf>) -> Result<Option<PathBuf>, NetworkError> {
    rasters.sort();
    match rasters.as_slice() {
        [] => Ok(None),
        [one] => {
            if layer::has_suffix(one.as_os_str(), ".tiff") {
                return Err(NetworkError::elevation(
                    one,
                    "the name of an elevation raster must end in .tif, not .tiff: rename it to \
                     .tif"
                        .into(),
                ));
            }
            // GeoTools takes the coordinate reference system of a `.prj`
            // file next to the raster over the GeoTIFF's own
            let prj = one.with_extension("prj");
            if prj.exists() {
                return Err(NetworkError::elevation(
                    one,
                    format!(
                        "the raster has a {} file next to it, whose coordinate reference \
                         system would take the place of the GeoTIFF's, and which \
                         Viafold does not read; remove it (the GeoTIFF's own system is then \
                         used)",
                        prj.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    ),
                ));
            }
            Ok(Some(one.clone()))
        }
        many => Err(NetworkError::elevation(
            dir,
            format!(
                "the directory has {} elevation rasters ({}); only one can be used, so keep exactly one",
                many.len(),
                many.iter()
                    .map(|p| p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}
