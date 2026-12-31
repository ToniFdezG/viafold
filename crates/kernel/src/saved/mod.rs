// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Saving a built network and reading it back ([`Network::save`],
//! [`Network::load`], [`Network::to_bytes`], [`Network::from_bytes`]).
//!
//! # The format (versions 7 and 8)
//!
//! Little-endian throughout. A header of 64 bytes:
//!
//! | bytes | |
//! |---|---|
//! | 0..8 | the signature `\x89VIAFOLD` |
//! | 8..12 | the format version, `u32` |
//! | 12..16 | zero |
//! | 16..48 | the version of viafold-kernel that wrote the file, UTF-8, padded with zeros |
//! | 48..56 | the length of everything after the header, `u64` |
//! | 56..64 | the checksum, `u64` |
//!
//! then the sections, each a header of 16 bytes (a tag of four ASCII
//! letters, four zero bytes, the length of its body as `u64`) and its
//! body, a whole number of 8-byte words. The checksum (64-bit FNV-1a over
//! 8-byte words) is that of everything after the header followed by the
//! header's first 56 bytes, so it covers every byte of the file but
//! itself. Version 8 changes only the STOP section. It stores pathway
//! lengths as metres (f64) instead of millimetres (i32). After the clock
//! flags it stores the level spans (f64) of untimed lifts. Both versions
//! use the same section order.
//!
//! | tag | |
//! |---|---|
//! | `STRT` | street vertices and edges |
//! | `SIDX` | the spatial index of the street edges |
//! | `RULE` | turn restrictions, the elevation model, slope factors |
//! | `FEED` | the GTFS feeds and what loading them found |
//! | `STOP` | transit stops |
//! | `SERV` | services (calendars) |
//! | `PATT` | routes, trip patterns, trips and their times |
//! | `SHAP` | shapes and the stops' places along them |
//! | `XFER` | transfers between stops |
//! | `WALK` | egress radius in millimeters |
//! | `NOTE` | the caller's notes ([`Network::set_note`]) |
//! | `SCEN` | the summary of the scenarios the network was derived with |
//!
//! A table of numbers is its length (`u64`) and its values in bulk,
//! padded with zeros to a multiple of 8 bytes; lists of lists are a table
//! of offsets and the items end to end; texts are a table of offsets and
//! their UTF-8 bytes (see [`io`]). What each section holds is in
//! `street/saved.rs` and `transit/saved.rs`.
//!
//! # Reading
//!
//! Readers check the signature, version, lengths, checksum and table indices.
//! The file reader decodes street columns in blocks and reuses a single
//! buffer across subsequent sections. A matching regular file length allows
//! bounded preallocation. Readers still check for short reads and extra data.

pub(crate) mod columns;
mod file;
pub use file::{GraphFile, GraphRevision};
pub(crate) mod io;
#[cfg(test)]
mod tests;

use crate::error::{NetworkErrorKind, SavedError};
use crate::street::saved as street;
use crate::transit::saved as transit;
use crate::{Network, NetworkError};
use io::{Bad, Checksum, Sink, Source};
use std::io::{Read as _, Seek as _, Write as _};
use std::path::Path;

const MAGIC: [u8; 8] = *b"\x89VIAFOLD";
/// New builds retain submillimetre pathway lengths and lift levels.
/// Never label a re-saved legacy graph as carrying those measurements.
pub(crate) const FORMAT: u32 = 8;
const LEGACY: u32 = 7;
const HEADER: usize = 64;
const SECTION_HEADER: usize = 16;
// Limit the initial reservation, even when a sparse file matches its header.
const MAX_HINT: u64 = 64 * 1024 * 1024;
/// Bytes of the header kept for the version of the crate.
const VERSION_BYTES: usize = 32;

/// The sections, in the order of the file.
const TAGS: [[u8; 4]; 12] = [
    *b"STRT", *b"SIDX", *b"RULE", *b"FEED", *b"STOP", *b"SERV", *b"PATT", *b"SHAP", *b"XFER",
    *b"WALK", *b"NOTE", *b"SCEN",
];

/// The header of a file whose sections take `payload` bytes, without its
/// checksum (the last 8 bytes, zero here).
fn header(payload: u64, format: u32) -> [u8; HEADER] {
    let mut h = [0u8; HEADER];
    h[..8].copy_from_slice(&MAGIC);
    h[8..12].copy_from_slice(&format.to_le_bytes());
    // a version too long for its place (none so far) is cut at a
    // character boundary
    let mut v = crate::VERSION;
    while v.len() > VERSION_BYTES {
        let mut end = v.len() - 1;
        while !v.is_char_boundary(end) {
            end -= 1;
        }
        v = &v[..end];
    }
    h[16..16 + v.len()].copy_from_slice(v.as_bytes());
    h[48..56].copy_from_slice(&payload.to_le_bytes());
    h
}

fn section_header(tag: [u8; 4], len: u64) -> [u8; SECTION_HEADER] {
    let mut h = [0u8; SECTION_HEADER];
    h[..4].copy_from_slice(&tag);
    h[8..].copy_from_slice(&len.to_le_bytes());
    h
}

/// Write the body of section `i` of `net` to `to`.
fn section(net: &Network, i: usize, to: &mut Sink) {
    let (layer, data) = (net.layer(), net.transit_pair().map(|p| p.1));
    match i {
        0 => street::save_arrays(net.street(), to),
        1 => street::save_index(net.street(), to),
        2 => street::save_rules(net.street(), to),
        3 => transit::save_feeds(layer, to),
        4 => transit::save_stops(layer, to),
        5 => transit::save_services(layer, to),
        6 => transit::save_patterns(layer, to),
        7 => transit::save_shapes(layer, to),
        8 => transit::save_transfers(data, to),
        9 => to.u64(crate::transit::walk::EGRESS_LIMIT_MM as u64),
        10 => {
            let notes = net.notes();
            to.strings(notes.len(), notes.iter().map(|n| n.0.as_str()));
            to.strings(notes.len(), notes.iter().map(|n| n.1.as_str()));
        }
        11 => transit::save_scenario(net.scenario(), to),
        _ => unreachable!("twelve sections"),
    }
}

/// Write the sections of `net` to `out`, a block at a time (each section
/// is gone through twice, first for its length, so that none is ever held
/// whole as bytes), and return the header to put before them.
fn write_sections(
    net: &Network,
    mut out: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<[u8; HEADER]> {
    let mut sum = Checksum::new();
    let mut payload = 0u64;
    let mut pass = |part: &[u8]| {
        sum.update(part);
        payload += part.len() as u64;
        out(part)
    };
    for (i, &tag) in TAGS.iter().enumerate() {
        let mut count = |_: &[u8]| Ok(());
        let mut to = Sink::to(&mut count);
        section(net, i, &mut to);
        let len = to.finish()?;
        pass(&section_header(tag, len))?;
        let mut to = Sink::to(&mut pass);
        section(net, i, &mut to);
        let written = to.finish()?;
        assert_eq!(written, len, "a section that changed while it was written");
    }
    let mut h = header(payload, net.graph_format());
    sum.update(&h[..56]);
    h[56..].copy_from_slice(&sum.value().to_le_bytes());
    Ok(h)
}

/// The header's fields, checked: the length of the sections and the
/// checksum and whether the station tables have legacy precision.
fn read_header(h: &[u8], file_len: Option<u64>) -> Result<(u64, u64, bool), SavedError> {
    if h.len() < HEADER || h[..8] != MAGIC {
        if matches!(
            h.get(..4),
            Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08")
        ) {
            return Err(SavedError {
                kind: NetworkErrorKind::GraphArchive,
                detail: "expected a saved graph, found a ZIP signature".into(),
            });
        }
        return Err(
            "not a Viafold network. Rebuild the graph from the original OSM and GTFS inputs".into(),
        );
    }
    let word = |at: usize| u64::from_le_bytes(h[at..at + 8].try_into().expect("8 bytes"));
    let format = word(8) as u32;
    if !matches!(format, LEGACY | FORMAT) {
        let by = &h[16..16 + VERSION_BYTES];
        let by = &by[..by.iter().position(|&b| b == 0).unwrap_or(by.len())];
        let by = match std::str::from_utf8(by) {
            Ok(v) if !v.is_empty() && v.chars().all(|c| c.is_ascii_graphic()) => v,
            _ => "of an unknown version",
        };
        let detail = format!(
            "the network was saved in format {format} by Viafold {by}, and this Viafold ({}) \
             reads formats {LEGACY} and {FORMAT}: build the network again and save it with this version",
            crate::VERSION
        );
        return Err(SavedError {
            kind: NetworkErrorKind::GraphVersion,
            detail,
        });
    }
    if word(8) >> 32 != 0 {
        return Err(damaged().into());
    }
    let payload = word(48);
    if payload % 8 != 0 || file_len.is_some_and(|n| n.checked_sub(HEADER as u64) != Some(payload)) {
        return Err(cut_short().into());
    }
    Ok((payload, word(56), format == LEGACY))
}

fn damaged() -> Bad {
    "the saved network is damaged (its checksum does not match its contents): build the network \
     again"
        .to_string()
}

fn cut_short() -> Bad {
    "the saved network is incomplete (the file ends before its announced length, or goes on \
     after it): save it again"
        .to_string()
}

/// A network being read, section by section.
#[derive(Default)]
struct Loader {
    legacy: bool,
    /// Sections read so far.
    done: usize,
    arrays: Option<street::Arrays>,
    index: Option<crate::street::link::EdgeIndex>,
    street: Option<crate::StreetNetwork>,
    feeds: Option<transit::Feeds>,
    stops: Option<transit::Stops>,
    services: Option<transit::Services>,
    patterns: Option<transit::Patterns>,
    layer: Option<crate::TransitLayer>,
    transfers: Option<Option<transit::Lists>>,
    data: Option<Option<crate::transit::matrix::TransitData>>,
    notes: Option<Vec<(String, String)>>,
    network: Option<Network>,
}

impl Loader {
    /// The length of the body of the next section, from its header.
    fn expect(&self, head: &[u8]) -> Result<u64, Bad> {
        let tag = TAGS.get(self.done).ok_or_else(cut_short)?;
        if head.len() != SECTION_HEADER || head[..4] != tag[..] || head[4..8] != [0; 4] {
            return Err(inconsistent("a section that is not the one expected"));
        }
        let len = u64::from_le_bytes(head[8..].try_into().expect("8 bytes"));
        if len % 8 != 0 {
            return Err(inconsistent(
                "a section that is not a whole number of words",
            ));
        }
        Ok(len)
    }

    /// Read the body of the next section.
    fn section(&mut self, body: &[u8]) -> Result<(), Bad> {
        let from = &mut Source::new(body);
        // the sections come in order, so what a section needs of the
        // earlier ones is there
        let missing = || inconsistent("a section out of order");
        match self.done {
            0 => {
                self.arrays = Some(
                    columns::Columns::decode(
                        &mut &*body,
                        body.len() as u64,
                        true,
                        street::load_arrays,
                    )
                    .map_err(|e| e.to_string())??,
                );
            }

            1 => {
                let n = self.arrays.as_ref().ok_or_else(missing)?.n_pairs();
                self.index = Some(street::load_index(from, n)?);
            }
            2 => {
                let (a, i) = (self.arrays.take(), self.index.take());
                let (a, i) = a.zip(i).ok_or_else(missing)?;
                self.street = Some(street::load_network(a, i, from)?);
            }
            3 => self.feeds = Some(transit::load_feeds(from)?),
            4 => {
                let nv = self.street.as_ref().ok_or_else(missing)?.n_vertices();
                self.stops = Some(transit::load_stops(from, nv, self.legacy)?);
            }
            5 => self.services = Some(transit::load_services(from)?),
            6 => {
                let stops = self.stops.as_ref().ok_or_else(missing)?.n();
                let services = self.services.as_ref().ok_or_else(missing)?.n();
                self.patterns = Some(transit::load_patterns(from, stops, services)?);
            }
            7 => {
                let parts = (
                    self.feeds.take().ok_or_else(missing)?,
                    self.stops.take().ok_or_else(missing)?,
                    self.services.take().ok_or_else(missing)?,
                    self.patterns.take().ok_or_else(missing)?,
                );
                self.layer = Some(transit::load_layer(
                    parts.0, parts.1, parts.2, parts.3, from,
                )?);
            }
            8 => {
                let n = self.layer.as_ref().ok_or_else(missing)?.n_stops();
                self.transfers = Some(transit::load_transfers(from, n)?);
            }
            9 => {
                let street = self.street.as_ref().ok_or_else(missing)?;
                let layer = self.layer.as_ref().ok_or_else(missing)?;
                let transfers = self.transfers.take().ok_or_else(missing)?;
                let data = transit::load_data(transfers, layer, street, from)?;
                self.data = Some(data);
            }
            10 => {
                let keys = from.strings_any("notes")?;
                let values = from.strings(keys.len(), "notes")?;
                from.end()?;
                if keys.windows(2).any(|w| w[0] >= w[1]) {
                    return Err("notes: keys out of order".to_string());
                }
                self.notes = Some(keys.into_iter().zip(values).collect());
            }
            11 => {
                let scenario = transit::load_scenario(from)?;
                let street = self.street.take().ok_or_else(missing)?;
                let layer = self.layer.take().ok_or_else(missing)?;
                let data = self.data.take().ok_or_else(missing)?;
                let notes = self.notes.take().ok_or_else(missing)?;
                self.network = Some(Network::from_parts(street, layer, data, notes, scenario));
            }
            _ => return Err(cut_short()),
        }
        self.done += 1;
        Ok(())
    }

    fn finish(self) -> Result<Network, Bad> {
        self.network.ok_or_else(cut_short)
    }
}

fn inconsistent(what: &str) -> Bad {
    format!("the saved network is not consistent ({what}): build the network again")
}

/// The tables of a section name what is wrong with them; the message
/// says what to do about it.
fn in_section(e: Bad) -> Bad {
    if e.starts_with("the saved network") {
        e
    } else {
        inconsistent(&e)
    }
}

fn from_bytes(bytes: &[u8]) -> Result<Network, SavedError> {
    let (_, checksum, legacy) = read_header(bytes, Some(bytes.len() as u64))?;
    let rest = &bytes[HEADER..];
    let mut sum = Checksum::new();
    sum.update(rest);
    sum.update(&bytes[..56]);
    if sum.value() != checksum {
        return Err(damaged().into());
    }
    let mut loader = Loader {
        legacy,
        ..Default::default()
    };
    let mut at = 0usize;
    while at < rest.len() {
        let head = rest.get(at..at + SECTION_HEADER).ok_or_else(cut_short)?;
        let len = usize::try_from(loader.expect(head)?).map_err(|_| cut_short())?;
        at += SECTION_HEADER;
        let end = at.checked_add(len).ok_or_else(cut_short)?;
        let body = rest.get(at..end).ok_or_else(cut_short)?;
        loader.section(body).map_err(in_section)?;
        at = end;
    }
    loader.finish().map_err(Into::into)
}

/// A stream that keeps the checksum and the count of what is read from
/// it.
struct Summed<R> {
    from: R,
    sum: Checksum,
    /// The bytes of a word that is not whole yet.
    part: Vec<u8>,
    read: u64,
}

impl<R: std::io::Read> std::io::Read for Summed<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.from.read(buf)?;
        self.read += n as u64;
        let mut new = &buf[..n];
        if !self.part.is_empty() {
            let fill = new.len().min(8 - self.part.len());
            self.part.extend_from_slice(&new[..fill]);
            new = &new[fill..];
            if self.part.len() == 8 {
                self.sum.update(&self.part);
                self.part.clear();
            }
        }
        let whole = new.len() / 8 * 8;
        self.sum.update(&new[..whole]);
        self.part.extend_from_slice(&new[whole..]);
        Ok(n)
    }
}

/// Read a saved network from a stream, one section in memory at a time.
/// As in [`from_bytes`], a file of another length than it announces, or
/// whose checksum does not match, is reported as such, rather than by the
/// first table of it that makes no sense: after such a table the rest of
/// the stream is read through, and thrown away, to tell.
fn from_reader(
    mut file: impl std::io::Read,
    file_len: Option<u64>,
) -> Result<Result<Network, SavedError>, std::io::Error> {
    let mut h = Vec::new();
    file.by_ref().take(HEADER as u64).read_to_end(&mut h)?;
    let (payload, checksum, legacy) = match read_header(&h, file_len) {
        Ok(x) => x,
        Err(e) => return Ok(Err(e)),
    };
    let mut file = Summed {
        from: file,
        sum: Checksum::new(),
        part: Vec::new(),
        read: 0,
    };
    let mut loader = Loader {
        legacy,
        ..Default::default()
    };
    let mut sections = || -> std::io::Result<Result<(), Bad>> {
        // Reuse one buffer for the full load. Only preallocate when the
        // announced payload matches the open regular file. Cap the hint
        // even for sparse files and check every read in case the file changed.
        let mut buf = Vec::new();
        let mut left = payload;
        while left > 0 {
            let Some(available) = left.checked_sub(SECTION_HEADER as u64) else {
                return Ok(Err(cut_short()));
            };
            buf.clear();
            file.by_ref()
                .take(SECTION_HEADER as u64)
                .read_to_end(&mut buf)?;
            let len = match loader.expect(&buf) {
                Ok(len) if len <= available => len,
                Ok(_) => return Ok(Err(cut_short())),
                Err(e) => return Ok(Err(e)),
            };
            left = available - len;
            if loader.done == 0 {
                match columns::Columns::decode(
                    &mut file,
                    len,
                    file_len.is_some(),
                    street::load_arrays,
                )? {
                    Ok(arrays) => {
                        loader.arrays = Some(arrays);
                        loader.done += 1;
                    }
                    Err(e) => return Ok(Err(in_section(e))),
                }
                continue;
            }
            buf.clear();
            if file_len.is_some() {
                buf.try_reserve_exact(len.min(MAX_HINT) as usize)
                    .map_err(std::io::Error::other)?;
            }
            file.by_ref().take(len).read_to_end(&mut buf)?;
            if buf.len() as u64 != len {
                return Ok(Err(cut_short()));
            }
            if let Err(e) = loader.section(&buf) {
                return Ok(Err(in_section(e)));
            }
        }
        Ok(Ok(()))
    };
    let read = sections()?;
    // the rest of the stream, if a section stopped the reading, and one
    // byte more than there should be
    let rest = (payload - file.read.min(payload)).saturating_add(1);
    std::io::copy(&mut file.by_ref().take(rest), &mut std::io::sink())?;
    if file.read != payload {
        return Ok(Err(cut_short().into()));
    }
    file.sum.update(&h[..56]);
    if file.sum.value() != checksum {
        return Ok(Err(damaged().into()));
    }
    Ok(read.and_then(|()| loader.finish()).map_err(Into::into))
}

impl Network {
    /// Storage format of a new graph made with this importer.
    pub const CURRENT_FORMAT: u32 = FORMAT;

    /// Format this network writes. A network loaded from version 7
    /// preserves that version until rebuilt from the original feeds.
    pub fn graph_format(&self) -> u32 {
        if self.layer().paths.legacy {
            LEGACY
        } else {
            FORMAT
        }
    }

    /// The network as bytes, to keep and give to [`Network::from_bytes`]
    /// later instead of building the network again: the streets, the
    /// public transport and the walking tables between them (whose
    /// computation is most of a build), in Viafold format. Saving
    /// the same network twice gives the same bytes.
    ///
    /// The contraction hierarchies and grid links that earlier calls left
    /// in the network are not saved; a network read back makes them again
    /// when it first needs them, as one just built does.
    ///
    /// [`Network::save`] writes the same bytes to a file without holding
    /// them all in memory.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER];
        let h = write_sections(self, |part| {
            bytes.extend_from_slice(part);
            Ok(())
        })
        .expect("writing to memory does not fail");
        bytes[..HEADER].copy_from_slice(&h);
        bytes
    }

    /// The network [`Network::to_bytes`] or [`Network::save`] wrote: it
    /// gives the same results as the network that was saved, in every
    /// function.
    ///
    /// Accepts versions 7 and 8. Invalid headers, unsupported formats,
    /// truncated data, mismatched checksums and inconsistent sections
    /// return an error before a network becomes available.
    pub fn from_bytes(bytes: &[u8]) -> Result<Network, NetworkError> {
        from_bytes(bytes).map_err(|e| NetworkError::saved(None, e))
    }

    /// Write the network to a file, to read back with [`Network::load`]
    /// instead of building it again (see [`Network::to_bytes`] for what
    /// is saved). The file is created, or replaced if it exists; it is
    /// written a block at a time, so that saving takes hardly any memory
    /// besides the network itself. The network is written to a temporary
    /// file beside `path` and renamed over it when complete, so that a
    /// save that fails or is interrupted leaves no incomplete file under
    /// that name, and a file that was there stays as it was. An error
    /// names the file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), NetworkError> {
        self.publish(path.as_ref(), true)
    }

    /// Make the completed graph visible only when the target is absent.
    /// Requires hard links in the output directory. A losing writer never
    /// opens or replaces another writer's target.
    pub fn save_new(&self, path: impl AsRef<Path>) -> Result<(), NetworkError> {
        self.publish(path.as_ref(), false)
    }

    fn publish(&self, path: &Path, replace: bool) -> Result<(), NetworkError> {
        crate::publication::publish(path, replace, |file| {
            file.write_all(&[0u8; HEADER])?;
            let h = write_sections(self, |part| file.write_all(part))?;
            file.seek(std::io::SeekFrom::Start(0))?;
            file.write_all(&h)
        })
        .map_err(|e| in_file(path, e))
    }

    /// Read a network from a file [`Network::save`] wrote (see
    /// [`Network::from_bytes`] for what is checked and when it is
    /// refused). The file is read section by section, so that loading
    /// takes little memory besides the network itself. An error names the
    /// file.
    pub fn load(path: impl AsRef<Path>) -> Result<Network, NetworkError> {
        let path = path.as_ref();
        let file = std::fs::File::open(path).map_err(|e| in_file(path, e))?;
        let file_len = file
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len());
        match from_reader(file, file_len) {
            Ok(Ok(network)) => Ok(network),
            Ok(Err(e)) => Err(NetworkError::saved(Some(path), e)),
            Err(e) => Err(in_file(path, e)),
        }
    }
}

fn in_file(path: &Path, e: std::io::Error) -> NetworkError {
    NetworkError::io(std::io::Error::new(
        e.kind(),
        format!("{}: {e}", path.display()),
    ))
}
