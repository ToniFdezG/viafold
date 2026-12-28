// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! CSV reading for GTFS tables, one record at a time, with the rules of
//! javacsv (`com.csvreader.CsvReader` 2.0) as gtfs-lib configures it for R5:
//! comma delimiter, `"` text qualifier with doubled quotes as the escape,
//! whitespace trimming, empty lines skipped, and the "safety switch" limits.
//!
//! - A record ends at CR, LF or CRLF (outside quotes).
//! - A field is quoted only when `"` is its first character after leading
//!   spaces and tabs. Inside quotes, `""` is a literal quote and line breaks
//!   are kept; after the closing quote everything up to the next delimiter
//!   or end of record is dropped. A quote anywhere else is a literal
//!   character. A quote left open at end of file ends the field there.
//! - Unquoted fields lose their leading and trailing spaces and tabs.
//! - A line with no characters at all is skipped; a line with only
//!   whitespace is a record with one empty field.
//! - A field longer than 100,000 characters, or a record of more than
//!   100,000 fields, is an error.
//! - A UTF-8 byte-order mark at the start is ignored.
//!
//! Records are handed to a callback and not kept, so memory stays
//! proportional to the typed rows the caller builds.

use std::fmt;

/// javacsv's `SafetySwitch` bounds: longest field (in UTF-16 code units, the
/// length of a Java string) and most fields in a record.
pub const MAX_FIELD_LEN: usize = 100_000;
pub const MAX_COLUMNS: usize = 100_000;

/// Column names of a table.
pub struct Header {
    names: Vec<String>,
}

impl Header {
    /// Index of a column, if present; of the last one of a repeated name
    /// (javacsv's map of header names keeps the last).
    pub fn col(&self, name: &str) -> Option<usize> {
        self.names.iter().rposition(|h| h == name)
    }
}

/// One record.
pub struct Row<'a> {
    fields: &'a [String],
}

impl Row<'_> {
    /// Field at column `c` as javacsv returns it (an unquoted field without
    /// its leading and trailing spaces and tabs, a quoted one as quoted:
    /// gtfs-lib trims nothing more); empty when the record is short or the
    /// column is absent.
    pub fn get(&self, c: Option<usize>) -> &str {
        c.and_then(|c| self.fields.get(c))
            .map_or("", String::as_str)
    }
}

/// A file that javacsv refuses to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvError {
    /// Field `column` (1-based) of the record starting at `line` is longer
    /// than [`MAX_FIELD_LEN`]; usually an unbalanced quote.
    FieldTooLong { line: usize, column: usize },
    /// The record starting at `line` has more than [`MAX_COLUMNS`] fields.
    TooManyColumns { line: usize },
}

impl fmt::Display for CsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CsvError::FieldTooLong { line, column } => write!(
                f,
                "line {line}: field {column} is longer than {MAX_FIELD_LEN} characters \
                 (an opening quote without a closing one?)"
            ),
            CsvError::TooManyColumns { line } => {
                write!(f, "line {line}: more than {MAX_COLUMNS} fields")
            }
        }
    }
}

impl std::error::Error for CsvError {}

pub(super) enum ReadError {
    Zip(super::zip::ZipError),
    Csv(CsvError),
}

/// Keep the ZIP error if a corrupt table also has an invalid CSV prefix.
/// A failed archive is never published, even if it yielded some records.
pub(super) fn for_each_row(
    archive: &super::zip::Archive,
    entry: &super::zip::Entry,
    mut handle: impl FnMut(&Header, usize, &Row),
) -> Result<Option<Header>, ReadError> {
    let mut records = Records::new();
    let mut first = true;
    let mut parsed = Ok(());
    archive
        .visit(entry, |mut block| {
            if parsed.is_err() {
                return;
            }
            if first {
                // The archive fills its first block unless it reaches EOF.
                block = block.strip_prefix(b"\xef\xbb\xbf").unwrap_or(block);
                first = false;
            }
            parsed = records.push(block, &mut handle);
        })
        .map_err(ReadError::Zip)?;
    parsed.map_err(ReadError::Csv)?;
    records.finish(&mut handle).map_err(ReadError::Csv)
}

#[inline]
fn is_blank(c: u8) -> bool {
    matches!(c, b' ' | b'\t')
}

#[inline]
fn ends_field(c: u8) -> bool {
    matches!(c, b',' | b'\r' | b'\n')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Leading,
    Bare,
    Quoted,
    AfterQuote,
    Discard,
}

/// Only split or quoted fields need a byte buffer. Decode once the
/// field ends so a UTF-8 scalar divided across blocks stays intact.
struct Records {
    header: Option<Header>,
    fields: Vec<String>,
    used: usize,
    pending: Vec<u8>,
    phase: Phase,
    active: bool,
    after_cr: bool,
    line: usize,
    record_line: usize,
}

impl Records {
    fn new() -> Self {
        Self {
            header: None,
            fields: Vec::new(),
            used: 0,
            pending: Vec::new(),
            phase: Phase::Leading,
            active: false,
            after_cr: false,
            line: 1,
            record_line: 1,
        }
    }

    fn long_field(&self) -> CsvError {
        if self.used == MAX_COLUMNS {
            CsvError::TooManyColumns {
                line: self.record_line,
            }
        } else {
            CsvError::FieldTooLong {
                line: self.record_line,
                column: self.used + 1,
            }
        }
    }

    // One UTF-16 code unit requires at most three UTF-8 bytes, including
    // invalid sequences replaced by U+FFFD. In a bare field keep a single
    // overflow byte when a very long suffix might still be trimmed.
    fn keep(&mut self, bytes: &[u8], trim: bool) -> Result<(), CsvError> {
        let room = 3 * MAX_FIELD_LEN + usize::from(trim) - self.pending.len();
        if bytes.len() > room && (!trim || !bytes[room..].iter().copied().all(is_blank)) {
            return Err(self.long_field());
        }
        self.pending
            .extend_from_slice(&bytes[..bytes.len().min(room)]);
        Ok(())
    }

    fn field(&mut self, bytes: &[u8], trim: bool) -> Result<(), CsvError> {
        if self.used == MAX_COLUMNS {
            return Err(CsvError::TooManyColumns {
                line: self.record_line,
            });
        }
        let mut raw = if self.pending.is_empty() {
            bytes
        } else {
            self.keep(bytes, trim)?;
            self.pending.as_slice()
        };
        if trim {
            while raw.last().is_some_and(|&c| is_blank(c)) {
                raw = &raw[..raw.len() - 1];
            }
        }
        if self.used == self.fields.len() {
            self.fields.push(String::new());
        }
        let field = &mut self.fields[self.used];
        field.clear();
        field.push_str(&String::from_utf8_lossy(raw));
        if field.len() > MAX_FIELD_LEN && field.encode_utf16().count() > MAX_FIELD_LEN {
            return Err(self.long_field());
        }
        self.used += 1;
        self.pending.clear();
        self.phase = Phase::Leading;
        Ok(())
    }

    fn record(&mut self, handle: &mut impl FnMut(&Header, usize, &Row)) {
        let fields = &self.fields[..self.used];
        if let Some(header) = &self.header {
            handle(header, self.record_line, &Row { fields });
        } else {
            self.header = Some(Header {
                names: fields.to_vec(),
            });
        }
        self.used = 0;
        self.active = false;
    }

    fn newline(&mut self, c: u8) {
        self.line += 1;
        self.record_line = self.line;
        self.after_cr = c == b'\r';
    }

    fn quoted(&mut self, bytes: &[u8]) -> Result<usize, CsvError> {
        let mut after_cr = self.pending.last() == Some(&b'\r');
        for (i, &c) in bytes.iter().enumerate() {
            if c == b'"' {
                self.keep(&bytes[..i], false)?;
                self.phase = Phase::AfterQuote;
                return Ok(i + 1);
            }
            if c == b'\r' || (c == b'\n' && !after_cr) {
                self.line += 1;
            }
            after_cr = c == b'\r';
        }
        self.keep(bytes, false)?;
        Ok(bytes.len())
    }

    fn push(
        &mut self,
        bytes: &[u8],
        handle: &mut impl FnMut(&Header, usize, &Row),
    ) -> Result<(), CsvError> {
        let mut i = 0;
        while i < bytes.len() {
            if self.after_cr {
                self.after_cr = false;
                if bytes[i] == b'\n' {
                    i += 1;
                    continue;
                }
            }
            if self.phase == Phase::Leading {
                if !self.active && matches!(bytes[i], b'\r' | b'\n') {
                    self.newline(bytes[i]);
                    i += 1;
                    continue;
                }
                self.active = true;
                while i < bytes.len() && is_blank(bytes[i]) {
                    i += 1;
                }
                if i == bytes.len() {
                    break;
                }
                if bytes[i] == b'"' {
                    self.phase = Phase::Quoted;
                    i += 1;
                    continue;
                }
                self.phase = Phase::Bare;
            }
            match self.phase {
                Phase::Bare => {
                    let start = i;
                    while i < bytes.len() && !ends_field(bytes[i]) {
                        i += 1;
                    }
                    if i == bytes.len() {
                        self.keep(&bytes[start..], true)?;
                        break;
                    }
                    self.field(&bytes[start..i], true)?;
                }
                Phase::Quoted => {
                    i += self.quoted(&bytes[i..])?;
                    continue;
                }
                Phase::AfterQuote if bytes[i] == b'"' => {
                    self.keep(b"\"", false)?;
                    self.phase = Phase::Quoted;
                    i += 1;
                    continue;
                }
                Phase::AfterQuote | Phase::Discard => {
                    self.phase = Phase::Discard;
                    while i < bytes.len() && !ends_field(bytes[i]) {
                        i += 1;
                    }
                    if i == bytes.len() {
                        break;
                    }
                    self.field(&[], false)?;
                }
                Phase::Leading => unreachable!(),
            }
            if bytes[i] != b',' {
                self.record(handle);
                self.newline(bytes[i]);
            }
            i += 1;
        }
        Ok(())
    }

    fn finish(
        mut self,
        handle: &mut impl FnMut(&Header, usize, &Row),
    ) -> Result<Option<Header>, CsvError> {
        if self.active {
            self.field(&[], self.phase == Phase::Bare)?;
            self.record(handle);
        }
        Ok(self.header)
    }
}

#[cfg(test)]
mod tests;
