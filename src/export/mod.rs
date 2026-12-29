//! Rectangular file exports. The stream and files consume the same rows.
#[cfg(feature = "parquet")]
mod columnar;
mod journeys;

use crate::{AccessibilityRequest, Engine, MatrixRequest};
use serde::{Deserialize, Serialize};
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// A single analytical request. The JSON representation matches the stream.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TableRequest {
    /// One record per destination, including unreachable cells.
    Matrix(MatrixRequest),
    /// A detailed clock and status per pair and service second.
    JourneyMatrix(crate::JourneyMatrixRequest),
    /// Elapsed seconds and status without the other journey fields.
    JourneyDurations(crate::JourneyMatrixRequest),
    /// One record per cutoff and opportunity column.
    Accessibility(AccessibilityRequest),
}

/// File format chosen by the output suffix.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TableFormat {
    /// Compressed Apache Parquet with native nulls.
    Parquet,
    /// UTF-8 CSV with a header and empty fields for nulls.
    Csv,
}

/// Counts refer to records in the complete file, excluding the CSV header.
#[derive(Debug, Serialize)]
pub struct ExportSummary {
    /// Table encoding.
    pub format: TableFormat,
    /// Total number of records, including null values.
    pub rows: u64,
    /// Missing results, including strict cells requiring estimates.
    pub nulls: u64,
}

#[derive(Clone, Copy)]
enum Measure {
    Minutes(Option<u32>),
    Score { cutoff: i32, value: Option<f64> },
}

impl Measure {
    fn missing(self) -> bool {
        matches!(self, Self::Minutes(None) | Self::Score { value: None, .. })
    }
}

struct Row {
    sample: i32,
    departure_s: i32,
    origin: i32,
    percentile: i32,
    index: i32,
    measure: Measure,
}

#[derive(Clone, Copy)]
struct Schema {
    date: i32,
    frequencies: bool,
    matrix: bool,
}

impl Engine {
    /// Route directly into a new Parquet or CSV file. A failed computation
    /// leaves the final path untouched. Requires same-directory hard links.
    /// Input order is preserved and indices are zero-based. See docs/export.md.
    pub fn export(
        &self,
        query: &TableRequest,
        path: impl AsRef<Path>,
    ) -> Result<ExportSummary, String> {
        let path = path.as_ref();
        let format = match path.extension().and_then(|v| v.to_str()) {
            Some("parquet") => TableFormat::Parquet,
            Some("csv") => TableFormat::Csv,
            _ => return Err("choose a new .parquet or .csv output".into()),
        };
        if path
            .try_exists()
            .map_err(|_| "cannot check export target")?
        {
            return Err("output already exists".into());
        }
        let m = match query {
            TableRequest::JourneyMatrix(q) => {
                return viafold_kernel::write_new(path, |file| {
                    journeys::write(self, q, file, format)
                })
                .map_err(|e| e.to_string());
            }
            TableRequest::JourneyDurations(q) => {
                return viafold_kernel::write_new(path, |file| {
                    journeys::durations(self, q, file, format)
                })
                .map_err(|e| e.to_string());
            }
            TableRequest::Matrix(m) => m,
            TableRequest::Accessibility(a) => &a.query,
        };
        if i32::try_from(m.origins.len()).is_err() || i32::try_from(m.destinations.len()).is_err() {
            return Err("table indices exceed the INT32 range".into());
        }
        let schema = Schema {
            date: i32::try_from(m.date).map_err(|_| "invalid table date")?,
            frequencies: self.network.transit().is_some_and(|l| l.has_frequencies()),
            matrix: matches!(query, TableRequest::Matrix(_)),
        };
        viafold_kernel::write_new(path, |file| {
            let mut summary = ExportSummary {
                format,
                rows: 0,
                nulls: 0,
            };
            let run = |write: &mut dyn FnMut(Row) -> io::Result<()>| {
                self.table_rows(query, |r| {
                    summary.nulls += u64::from(r.measure.missing());
                    summary.rows += 1;
                    write(r).map_err(|e| e.to_string())
                })
                .map_err(io::Error::other)
            };
            match format {
                TableFormat::Csv => csv(file, schema, run)?,
                #[cfg(feature = "parquet")]
                TableFormat::Parquet => columnar::parquet(file, schema, run)?,
                #[cfg(not(feature = "parquet"))]
                TableFormat::Parquet => {
                    return Err(io::Error::other("rebuild with the parquet feature"));
                }
            }
            Ok(summary)
        })
        .map_err(|e| e.to_string())
    }

    fn table_rows(
        &self,
        query: &TableRequest,
        mut emit: impl FnMut(Row) -> Result<(), String>,
    ) -> Result<(), String> {
        // Analysis validates all clocks, window counts, opportunity counts and
        // percentile ranges. All input axes fit i32 after validation.
        match query {
            TableRequest::JourneyMatrix(_) | TableRequest::JourneyDurations(_) => {
                Err("expected a sampled analysis".into())
            }
            TableRequest::Matrix(m) => self.matrix(m, |r| {
                for (j, &minutes) in r.minutes.iter().enumerate() {
                    emit(Row {
                        sample: r.sample as i32,
                        departure_s: r.departure_s as i32,
                        origin: r.origin as i32,
                        percentile: r.percentile,
                        index: j as i32,
                        measure: Measure::Minutes(minutes),
                    })?;
                }
                Ok(())
            }),
            TableRequest::Accessibility(a) => self.accessibility(a, |s| {
                for (i, &cutoff) in s.cutoffs.iter().enumerate() {
                    let value = s.values.map(|v| v[i]);
                    if value.is_some_and(|v| !v.is_finite()) {
                        return Err("nonfinite accessibility value".into());
                    }
                    emit(Row {
                        sample: s.sample as i32,
                        departure_s: s.departure_s as i32,
                        origin: s.origin as i32,
                        percentile: s.percentile,
                        index: s.opportunity as i32,
                        measure: Measure::Score { cutoff, value },
                    })?;
                }
                Ok(())
            }),
        }
    }
}

type Sink<'a, T = Row> = dyn FnMut(T) -> io::Result<()> + 'a;

fn csv(
    file: &mut std::fs::File,
    schema: Schema,
    run: impl for<'a> FnOnce(&'a mut Sink<'a>) -> io::Result<()>,
) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(64 * 1024, file);
    let columns = if schema.matrix {
        "destination,minutes"
    } else {
        "opportunity,cutoff_minutes,value"
    };
    writeln!(
        out,
        "date,sample,departure_s,origin,percentile,network_has_frequencies,{columns}"
    )?;
    run(&mut |r| {
        write!(
            out,
            "{},{},{},{},{},{},{},",
            schema.date,
            r.sample,
            r.departure_s,
            r.origin,
            r.percentile,
            schema.frequencies,
            r.index
        )?;
        match r.measure {
            Measure::Minutes(Some(m)) => write!(out, "{m}")?,
            Measure::Minutes(None) => {}
            Measure::Score { cutoff, value } => {
                write!(out, "{cutoff},")?;
                if let Some(v) = value {
                    write!(out, "{v}")?;
                }
            }
        }
        writeln!(out)
    })?;
    out.flush()
}
