// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Public transport: the transit layer built from GTFS, stop linking,
//! transfers and RAPTOR, following R5 7.6.

pub(crate) mod accessibility;
pub(crate) mod bitset;
pub(crate) mod decay;
pub(crate) mod egress;
pub(crate) mod events;
pub(crate) mod expanded;
pub(crate) mod input;
pub(crate) mod labels;
mod last_mile;
pub(crate) mod layer;
pub(crate) mod links;
pub(crate) mod matrix;
pub(crate) mod mcraptor;

pub(crate) mod pareto;
pub(crate) mod raptor;
pub(crate) mod routes;
pub(crate) mod rules;
pub(crate) mod sampling;
pub(crate) mod saved;
pub(crate) mod speed;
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

// Both journey and matrix preparation check progress at the same
// intervals. A pattern can contain many trips, so scan it in blocks too.
pub(crate) const PATTERNS_PER_CHECK: usize = 64;
pub(crate) const RECORDS_PER_CHECK: usize = 256;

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
    let (mut net, stations) = build_network_from_bytes(pbf_name, pbf, opts)?;
    let rows = if opts.ignore_gtfs_errors {
        crate::gtfs::feed::RowSource::Direct
    } else {
        crate::gtfs::feed::RowSource::Validated
    };
    let mut layer =
        TransitLayer::from_feeds(feeds()?, Limits::default(), rows, &stations, opts.profile)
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
