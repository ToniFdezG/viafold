// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The error of building a network.

use crate::gtfs::GtfsError;
use crate::osm::pbf::PbfError;
use std::fmt;

/// A stable category suitable for diagnostics that must omit local paths
/// and data supplied by the graph producer. Use [NetworkError::kind].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum NetworkErrorKind {
    /// An I/O operation reported a missing file or directory.
    NotFound,
    /// A ZIP signature appeared in place of a saved graph. No entries were read.
    GraphArchive,
    /// The graph signature matched but its format revision is unsupported.
    GraphVersion,
    /// Other build, storage or decoding failure, including a corrupt graph.
    Other,
}

/// Keep the reason from the decoder even when an I/O adapter adds context.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct SavedError {
    pub(crate) kind: NetworkErrorKind,
    pub(crate) detail: String,
}

impl From<&str> for SavedError {
    fn from(detail: &str) -> Self {
        detail.to_owned().into()
    }
}

impl From<String> for SavedError {
    fn from(detail: String) -> Self {
        Self {
            kind: NetworkErrorKind::Other,
            detail,
        }
    }
}

/// Why a network could not be built: a file or directory that cannot be
/// read, a malformed or empty `.pbf` file, a malformed GTFS feed or one
/// with errors of priority `HIGH`, or a directory without a `.pbf`
/// file. Or why a saved network could not be written or read back
/// ([`Network::save`](crate::Network::save),
/// [`Network::load`](crate::Network::load)). The message names the file
/// at fault.
#[derive(Debug)]
pub struct NetworkError(Repr);

#[derive(Debug)]
enum Repr {
    Io(std::io::Error),
    Osm(PbfError),
    Gtfs(GtfsError),
    /// The data directory holds no `.pbf` file.
    NoPbf(std::path::PathBuf),
    /// The elevation raster cannot be read or applied.
    Elevation(std::path::PathBuf, String),
    /// A saved network that cannot be read, and its file if it is one.
    Saved(Option<std::path::PathBuf>, SavedError),
}

impl NetworkError {
    /// Classify the failure without parsing its display text. A ZIP
    /// signature alone does not establish that the input contains GTFS.
    pub fn kind(&self) -> NetworkErrorKind {
        match &self.0 {
            Repr::Io(e) if e.kind() == std::io::ErrorKind::NotFound => NetworkErrorKind::NotFound,
            Repr::Saved(_, e) => e.kind,
            _ => NetworkErrorKind::Other,
        }
    }

    pub(crate) fn io(e: std::io::Error) -> Self {
        NetworkError(Repr::Io(e))
    }

    pub(crate) fn no_pbf(dir: &std::path::Path) -> Self {
        NetworkError(Repr::NoPbf(dir.to_path_buf()))
    }

    pub(crate) fn elevation(file: &std::path::Path, msg: String) -> Self {
        NetworkError(Repr::Elevation(file.to_path_buf(), msg))
    }

    pub(crate) fn saved(file: Option<&std::path::Path>, msg: SavedError) -> Self {
        NetworkError(Repr::Saved(file.map(std::path::Path::to_path_buf), msg))
    }

    // Constructors rather than `From` impls, which would show the internal
    // error types in the documentation.
    pub(crate) fn osm(e: PbfError) -> Self {
        NetworkError(Repr::Osm(e))
    }

    pub(crate) fn gtfs(e: GtfsError) -> Self {
        NetworkError(Repr::Gtfs(e))
    }

    /// When the build failed because GTFS feeds have errors of priority
    /// `HIGH`: each such feed, as named
    /// in the build, with its number of `HIGH` errors, in loading order.
    /// [`gtfs_errors`](crate::gtfs_errors) lists the errors. `None` for any
    /// other error.
    pub fn high_priority_gtfs_errors(&self) -> Option<Vec<(&std::path::Path, usize)>> {
        match &self.0 {
            Repr::Gtfs(GtfsError::HighPriority(feeds)) => {
                Some(feeds.iter().map(|(p, n)| (p.as_path(), *n)).collect())
            }
            _ => None,
        }
    }
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Repr::Io(e) => write!(f, "{e}"),
            Repr::Osm(e) => write!(f, "{e}"),
            Repr::Gtfs(e) => write!(f, "{e}"),
            Repr::Elevation(file, msg) => write!(f, "{}: {msg}", file.display()),
            Repr::Saved(Some(file), e) => write!(f, "{}: {}", file.display(), e.detail),
            Repr::Saved(None, e) => f.write_str(&e.detail),
            Repr::NoPbf(dir) => {
                write!(f, "{}: the directory has no .pbf file", dir.display())
            }
        }
    }
}

impl std::error::Error for NetworkError {}
