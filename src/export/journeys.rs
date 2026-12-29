//! Explicit clock/status fields for detailed queries. Keep analytical
//! percentiles and their whole-minute columns out of this schema.
use super::{Engine, ExportSummary, TableFormat};
use crate::{JourneyCell, JourneyDuration, JourneyMatrixRequest};
use std::fs::File;
use std::io::{self, BufWriter, Write};

#[derive(Clone, Copy)]
enum Status {
    Found,
    Unreachable,
    EstimatesRequired,
}

impl Status {
    const NAMES: [&'static str; 3] = ["found", "unreachable", "estimates_required"];
}

struct Record<const N: usize> {
    axes: [i32; 5],
    arrive_by: bool,
    status: Status,
    values: Option<([i32; N], bool)>,
}

impl<const N: usize> Record<N> {
    fn new(
        q: &JourneyMatrixRequest,
        origin: usize,
        sample: usize,
        destination: usize,
        (status, data): (Status, Option<([u32; N], bool)>),
    ) -> Self {
        // Query validation bounds all indices and clocks below INT32_MAX.
        Self {
            axes: [
                q.date as i32,
                origin as i32,
                sample as i32,
                q.at_s[sample] as i32,
                destination as i32,
            ],
            arrive_by: q.arrive_by,
            status,
            values: data.map(|(fields, estimated)| (fields.map(|n| n as i32), estimated)),
        }
    }

    fn csv(&self, out: &mut impl Write) -> io::Result<()> {
        for n in self.axes {
            write!(out, "{n},")?;
        }
        write!(
            out,
            "{},{}",
            self.arrive_by,
            Status::NAMES[self.status as usize]
        )?;
        if let Some((values, estimated)) = self.values {
            for n in values {
                write!(out, ",{n}")?;
            }
            writeln!(out, ",{estimated}")
        } else {
            for _ in 0..N {
                out.write_all(b",")?;
            }
            writeln!(out, ",")
        }
    }
}

pub(super) fn write(
    engine: &Engine,
    q: &JourneyMatrixRequest,
    file: &mut File,
    format: TableFormat,
) -> io::Result<ExportSummary> {
    let fields = [
        "departure_s",
        "arrival_s",
        "duration_s",
        "walking_s",
        "boardings",
    ];
    write_columns(file, format, "journey_matrix", fields, |sink| {
        engine.journey_matrix(q, |r| {
            for (j, &cell) in r.cells.iter().enumerate() {
                let item = match cell {
                    JourneyCell::Unreachable => (Status::Unreachable, None),
                    JourneyCell::EstimatesRequired => (Status::EstimatesRequired, None),
                    JourneyCell::Found {
                        departure_s,
                        arrival_s,
                        duration_s,
                        walking_s,
                        boardings,
                        estimated,
                    } => (
                        Status::Found,
                        Some((
                            [departure_s, arrival_s, duration_s, walking_s, boardings],
                            estimated,
                        )),
                    ),
                };
                sink(Record::new(q, r.origin, r.sample, j, item))?;
            }
            Ok(())
        })
    })
}

pub(super) fn durations(
    engine: &Engine,
    q: &JourneyMatrixRequest,
    file: &mut File,
    format: TableFormat,
) -> io::Result<ExportSummary> {
    write_columns(file, format, "journey_durations", ["duration_s"], |sink| {
        engine.journey_durations(q, |r| {
            for (j, &cell) in r.cells.iter().enumerate() {
                let item = match cell {
                    JourneyDuration::Unreachable => (Status::Unreachable, None),
                    JourneyDuration::EstimatesRequired => (Status::EstimatesRequired, None),
                    JourneyDuration::Found {
                        duration_s,
                        estimated,
                    } => (Status::Found, Some(([duration_s], estimated))),
                };
                sink(Record::new(q, r.origin, r.sample, j, item))?;
            }
            Ok(())
        })
    })
}

fn write_columns<const N: usize>(
    file: &mut File,
    format: TableFormat,
    _name: &str,
    fields: [&str; N],
    rows: impl FnOnce(&mut dyn FnMut(Record<N>) -> Result<(), String>) -> Result<(), String>,
) -> io::Result<ExportSummary> {
    let mut summary = ExportSummary {
        format,
        rows: 0,
        nulls: 0,
    };
    let run = |sink: &mut super::Sink<'_, Record<N>>| {
        rows(&mut |record| {
            summary.rows += 1;
            summary.nulls += u64::from(record.values.is_none());
            sink(record).map_err(|e| e.to_string())
        })
        .map_err(io::Error::other)
    };
    match format {
        TableFormat::Csv => {
            let mut out = BufWriter::with_capacity(64 * 1024, file);
            writeln!(
                out,
                "date,origin,sample,at_s,destination,arrive_by,status,{},estimated",
                fields.join(",")
            )?;
            run(&mut |record| record.csv(&mut out))?;
            out.flush()?;
        }
        #[cfg(feature = "parquet")]
        TableFormat::Parquet => {
            let schema = typed::schema(_name, &fields);
            super::columnar::write_groups(file, &schema, run, typed::group)?
        }
        #[cfg(not(feature = "parquet"))]
        TableFormat::Parquet => return Err(io::Error::other("rebuild with the parquet feature")),
    }
    Ok(summary)
}

#[cfg(feature = "parquet")]
mod typed {
    use super::{File, Record};
    use crate::export::columnar::{check_group, column};
    use parquet::{
        data_type::{BoolType, ByteArray, ByteArrayType, Int32Type},
        errors::Result,
        file::writer::SerializedFileWriter,
    };

    pub(super) fn schema(name: &str, fields: &[&str]) -> String {
        let optional = fields
            .iter()
            .map(|n| format!("OPTIONAL INT32 {n};"))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "message {name} {{
        REQUIRED INT32 date;
        REQUIRED INT32 origin;
        REQUIRED INT32 sample;
        REQUIRED INT32 at_s;
        REQUIRED INT32 destination;
        REQUIRED BOOLEAN arrive_by;
        REQUIRED BINARY status (UTF8);
        {optional}
        OPTIONAL BOOLEAN estimated;
    }}"
        )
    }

    pub(super) fn group<const N: usize>(
        writer: &mut SerializedFileWriter<&mut File>,
        rows: &[Record<N>],
    ) -> Result<()> {
        let mut g = writer.next_row_group()?;
        let mut ints = Vec::with_capacity(rows.len());
        for i in 0..5 {
            ints.clear();
            ints.extend(rows.iter().map(|r| r.axes[i]));
            column::<Int32Type>(&mut g, &ints, None)?;
        }
        let mut flags: Vec<bool> = rows.iter().map(|r| r.arrive_by).collect();
        column::<BoolType>(&mut g, &flags, None)?;
        let names = super::Status::NAMES.map(ByteArray::from);
        let status: Vec<_> = rows
            .iter()
            .map(|r| names[r.status as usize].clone())
            .collect();
        column::<ByteArrayType>(&mut g, &status, None)?;
        let present: Vec<_> = rows.iter().map(|r| i16::from(r.values.is_some())).collect();
        for i in 0..N {
            ints.clear();
            ints.extend(rows.iter().filter_map(|r| r.values.map(|(v, _)| v[i])));
            column::<Int32Type>(&mut g, &ints, Some(&present))?;
        }
        flags.clear();
        flags.extend(rows.iter().filter_map(|r| r.values.map(|(_, v)| v)));
        column::<BoolType>(&mut g, &flags, Some(&present))?;
        check_group(g, rows.len())
    }
}
