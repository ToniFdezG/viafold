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

/// Error of [`for_each_row`]: the file itself, or the callback.
#[derive(Debug)]
pub enum ReadError<E> {
    Csv(CsvError),
    Callback(E),
}

#[inline]
fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

#[inline]
fn ends_field(c: u8) -> bool {
    c == b',' || c == b'\r' || c == b'\n'
}

/// Length of `s` as a Java string (UTF-16 code units).
fn java_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Call `f(header, line, row)` for every record after the header, where
/// `line` is the 1-based line of the file on which the record starts.
/// Returns the header, or `None` for input without any record.
pub fn for_each_row<E>(
    bytes: &[u8],
    mut f: impl FnMut(&Header, usize, &Row) -> Result<(), E>,
) -> Result<Option<Header>, ReadError<E>> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let n = bytes.len();
    let mut header: Option<Header> = None;
    // Field buffers are reused across records: `fields[..used]` is the record.
    let mut fields: Vec<String> = Vec::new();
    let mut raw: Vec<u8> = Vec::new();
    let mut line = 1usize;
    let mut i = 0usize;
    while i < n {
        // Empty line: skipped.
        match bytes[i] {
            b'\n' => {
                i += 1;
                line += 1;
                continue;
            }
            b'\r' => {
                i += 1;
                if bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
                line += 1;
                continue;
            }
            _ => {}
        }
        let record_line = line;
        let mut used = 0usize;
        loop {
            while i < n && is_blank(bytes[i]) {
                i += 1;
            }
            raw.clear();
            if i < n && bytes[i] == b'"' {
                i += 1;
                while i < n {
                    let c = bytes[i];
                    if c == b'"' {
                        if bytes.get(i + 1) == Some(&b'"') {
                            raw.push(b'"');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    if c == b'\n' || (c == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                        line += 1;
                    }
                    raw.push(c);
                    i += 1;
                }
                // Text between the closing quote and the delimiter is dropped.
                while i < n && !ends_field(bytes[i]) {
                    i += 1;
                }
            } else {
                let start = i;
                while i < n && !ends_field(bytes[i]) {
                    i += 1;
                }
                let mut end = i;
                while end > start && is_blank(bytes[end - 1]) {
                    end -= 1;
                }
                raw.extend_from_slice(&bytes[start..end]);
            }
            if used == MAX_COLUMNS {
                return Err(ReadError::Csv(CsvError::TooManyColumns {
                    line: record_line,
                }));
            }
            if used == fields.len() {
                fields.push(String::new());
            }
            let field = &mut fields[used];
            field.clear();
            field.push_str(&String::from_utf8_lossy(&raw));
            used += 1;
            // UTF-16 length never exceeds the UTF-8 length.
            if field.len() > MAX_FIELD_LEN && java_len(field) > MAX_FIELD_LEN {
                return Err(ReadError::Csv(CsvError::FieldTooLong {
                    line: record_line,
                    column: used,
                }));
            }
            if i < n && bytes[i] == b',' {
                i += 1;
                continue;
            }
            if i < n {
                if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                i += 1;
                line += 1;
            }
            break;
        }
        let record = &fields[..used];
        match &header {
            None => {
                header = Some(Header {
                    names: record.to_vec(),
                });
            }
            Some(h) => f(h, record_line, &Row { fields: record }).map_err(ReadError::Callback)?,
        }
    }
    Ok(header)
}
