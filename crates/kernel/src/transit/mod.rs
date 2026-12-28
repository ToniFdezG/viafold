// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Public transport: the transit layer built from GTFS, stop linking,
//! transfers and RAPTOR, following R5 7.6.

pub(crate) mod accessibility;
pub(crate) mod decay;
pub(crate) mod egress;
pub(crate) mod expanded;
mod last_mile;
pub(crate) mod layer;
pub(crate) mod links;
pub(crate) mod matrix;
pub(crate) mod mcraptor;

pub(crate) mod pareto;
pub(crate) mod raptor;
pub(crate) mod routes;
pub(crate) mod rules;
pub(crate) mod saved;
mod speed;
pub(crate) mod station;
pub(crate) mod update;
pub(crate) mod walk;
pub(crate) mod window;

pub(crate) use layer::{gtfs_files_in_dir, TransitLayer};

use crate::gtfs::zip::Limits;
use crate::gtfs::GtfsError;
use crate::street::build::build_network_from_bytes;
use crate::street::{BuildOptions, StreetNetwork};
use crate::NetworkError;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// The work of [`crate::build_from_dir`].
pub(crate) fn build_from_dir(
    dir: impl AsRef<Path>,
    opts: &BuildOptions,
) -> Result<(StreetNetwork, TransitLayer), NetworkError> {
    let dir = dir.as_ref();
    let io = |e: std::io::Error| {
        NetworkError::io(std::io::Error::new(
            e.kind(),
            format!("{}: {e}", dir.display()),
        ))
    };
    // Of the files of the directory, the last `.pbf` listed is kept, and
    // the last file whose name ends in `.tif` or `.tiff` as the raster.
    let mut pbf = None;
    let mut rasters = Vec::new();
    for e in std::fs::read_dir(dir).map_err(io)? {
        let e = e.map_err(io)?;
        let name = e.file_name();
        if layer::has_suffix(&name, ".pbf") {
            pbf = Some(e.path());
        }
        if layer::has_suffix(&name, ".tif") || layer::has_suffix(&name, ".tiff") {
            rasters.push(e.path());
        }
    }
    let pbf = pbf.ok_or_else(|| NetworkError::no_pbf(dir))?;
    let raster = if opts.elevation == crate::Elevation::None {
        None
    } else {
        raster_in_dir(dir, rasters)?
    };
    let bytes = std::fs::read(&pbf).map_err(|e| {
        use crate::osm::pbf::PbfError;
        NetworkError::osm(PbfError::InFile {
            path: pbf.clone(),
            error: Box::new(PbfError::Io(e)),
        })
    })?;
    // The street network is built before the feeds are listed, and each
    // feed is read only when its turn comes, so that no more than one
    // `.zip` is held in memory at a time.
    build(&pbf, Cow::Owned(bytes), raster, opts, || {
        let feeds = gtfs_files_in_dir(dir).map_err(io)?;
        Ok(feeds.into_iter().map(|p| layer::read_feed_file(&p)))
    })
}

/// A file's name and bytes.
type Named = (PathBuf, Cow<'static, [u8]>);

/// The elevation raster of a data directory, read, from the files whose
/// names end in `.tif` or `.tiff` (in lower case): none, or exactly one
/// `.tif` file. Which of several rasters would be read depends on the
/// order the file system lists them in, so more than one is an error; and
/// for a `.tiff` file R5 looks for the same name ending in `.tif` and
/// fails, which is an error here too, as is a `.prj` file of the same
/// name (see below).
fn raster_in_dir(dir: &Path, mut rasters: Vec<PathBuf>) -> Result<Option<Named>, NetworkError> {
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
                         peabiru does not read; remove it (the GeoTIFF's own system is then \
                         used)",
                        prj.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    ),
                ));
            }
            let bytes = std::fs::read(one).map_err(|e| {
                NetworkError::io(std::io::Error::new(e.kind(), format!("{}: {e}", one.display())))
            })?;
            Ok(Some((one.clone(), Cow::Owned(bytes))))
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

/// The work of [`crate::build_from_bytes`].
pub(crate) fn build_from_bytes(
    pbf: &[u8],
    feeds: &[(&str, &[u8])],
    opts: &BuildOptions,
) -> Result<(StreetNetwork, TransitLayer), NetworkError> {
    build(
        Path::new("OpenStreetMap data"),
        Cow::Borrowed(pbf),
        None,
        opts,
        || {
            Ok(feeds
                .iter()
                .map(|&(name, bytes)| Ok((PathBuf::from(name), Cow::Borrowed(bytes)))))
        },
    )
}

/// The work of [`crate::build_from_bytes_with_elevation`].
pub(crate) fn build_from_bytes_with_elevation(
    pbf: &[u8],
    feeds: &[(&str, &[u8])],
    raster: &[u8],
    opts: &BuildOptions,
) -> Result<(StreetNetwork, TransitLayer), NetworkError> {
    build(
        Path::new("OpenStreetMap data"),
        Cow::Borrowed(pbf),
        Some((PathBuf::from("elevation raster"), Cow::Borrowed(raster))),
        opts,
        || {
            Ok(feeds
                .iter()
                .map(|&(name, bytes)| Ok((PathBuf::from(name), Cow::Borrowed(bytes)))))
        },
    )
}

/// The one way a network is built: the streets from the `.pbf` bytes
/// (errors name it `pbf_name`; the bytes are let go of once read), then
/// the feeds `feeds()` lists, read one after the other, then the stops
/// linked to the streets.
fn build<'a, F>(
    pbf_name: &Path,
    pbf: Cow<'_, [u8]>,
    raster: Option<(PathBuf, Cow<'_, [u8]>)>,
    opts: &BuildOptions,
    feeds: impl FnOnce() -> Result<F, NetworkError>,
) -> Result<(StreetNetwork, TransitLayer), NetworkError>
where
    F: Iterator<Item = Result<(PathBuf, Cow<'a, [u8]>), GtfsError>>,
{
    let (mut net, stations) = build_network_from_bytes(pbf_name, &pbf, opts)?;
    drop(pbf);
    let check = if opts.ignore_gtfs_errors {
        layer::FeedCheck::None
    } else if opts.n_threads != 1 && crate::sys::cores() > 1 {
        layer::FeedCheck::Parallel
    } else {
        layer::FeedCheck::Sequential
    };
    let mut layer =
        TransitLayer::from_feeds(feeds()?, Limits::default(), check, &stations, opts.profile)
            .map_err(NetworkError::gtfs)?;
    // The only change to a network after it is built, and before anyone
    // can route on it (see `StreetNetwork`).
    layer.link_stops(&mut net);
    // The slope costs are added last, as in R5,
    // when every edge (stop connectors and park-and-rides included) exists.
    if let Some((name, bytes)) = raster {
        if opts.elevation != crate::Elevation::None {
            let threads = if opts.n_threads == 0 {
                crate::sys::cores()
            } else {
                opts.n_threads.min(crate::sys::cores())
            };
            crate::elevation::apply(&mut net, &bytes, opts.elevation, threads)
                .map_err(|m| NetworkError::elevation(&name, m))?;
        }
    }
    Ok((net, layer))
}
