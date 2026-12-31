//! Pin a single saved graph between the size check and decoding.

use super::{from_reader, read_header, HEADER};
use crate::error::SavedError;
use crate::{Network, NetworkError};
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::Path;

/// Identity advertised by a saved graph's header, including its checksum.
///
/// Compare revisions only for immutable files from a trusted publisher.
/// The checksum detects accidental damage. A header can be read before
/// verifying the payload, so only publish a revision after [GraphFile::load].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GraphRevision([u8; HEADER]);

/// An open regular file with a checked graph header and declared byte size.
///
/// Publish replacements by atomic rename as [Network::save] does. An
/// existing handle keeps reading the previous file. In-place mutation
/// is unsupported.
pub struct GraphFile {
    file: File,
    revision: GraphRevision,
    len: u64,
}

impl GraphFile {
    /// Check the header and size without allocating the graph. The maximum
    /// includes the header. Reject non-regular files, I/O errors, unknown
    /// formats, inconsistent lengths and files larger than `max_bytes`.
    /// This limits the saved input. Decoded indexes need additional memory.
    pub fn open(path: impl AsRef<Path>, max_bytes: u64) -> Result<Self, NetworkError> {
        let path = path.as_ref();
        // Reject named pipes before opening. Only trust the descriptor
        // for the length, since a publisher may replace the path.
        let regular = |metadata: fs::Metadata| {
            if !metadata.is_file() {
                return Err(invalid("expected a regular graph file".into()));
            }
            Ok(metadata.len())
        };
        regular(fs::metadata(path).map_err(NetworkError::io)?)?;
        let mut file = File::open(path).map_err(NetworkError::io)?;
        let len = regular(file.metadata().map_err(NetworkError::io)?)?;
        if len > max_bytes {
            return Err(invalid("saved graph exceeds the byte limit".into()));
        }
        let mut header = [0; HEADER];
        // A short file may still carry an archive signature. Inspect only
        // bytes from this descriptor, without reopening or extracting it.
        let prefix = &mut header[..len.min(HEADER as u64) as usize];
        file.read_exact(prefix).map_err(NetworkError::io)?;
        read_header(prefix, Some(len)).map_err(invalid)?;
        Ok(Self {
            file,
            revision: GraphRevision(header),
            len,
        })
    }

    /// Header identity for comparisons before a refresh.
    pub fn revision(&self) -> GraphRevision {
        self.revision
    }

    /// Size in bytes reported by the open file, including its header.
    pub fn len_bytes(&self) -> u64 {
        self.len
    }

    /// Read and validate this revision without reopening the path.
    /// Apply the same section, checksum and trailing byte checks as
    /// [Network::load]. An error leaves no partially decoded network.
    pub fn load(self) -> Result<Network, NetworkError> {
        let input = Cursor::new(self.revision.0).chain(self.file);
        from_reader(input, Some(self.len))
            .map_err(NetworkError::io)?
            .map_err(invalid)
    }
}

fn invalid(message: SavedError) -> NetworkError {
    NetworkError::saved(None, message)
}
