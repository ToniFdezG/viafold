//! Explicit clock/status fields for detailed queries. Keep analytical
//! percentiles and their whole-minute columns out of this schema.
use super::{Engine, ExportSummary, TableFormat};
use crate::{JourneyCell, JourneyMatrixRequest};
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

struct Record {
    axes: [i32; 5],
    arrive_by: bool,
    status: Status,
    values: Option<([i32; 5], bool)>,
}

impl Record {
    fn new(
        q: &JourneyMatrixRequest,
        origin: usize,
        sample: usize,
        destination: usize,
        cell: JourneyCell,
    ) -> Self {
        let (status, values) = match cell {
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
                    [departure_s, arrival_s, duration_s, walking_s, boardings].map(|n| n as i32),
                    estimated,
                )),
            ),
        };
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
            values,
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
            writeln!(out, ",,,,,,")
        }
    }
}

pub(super) fn write(
    engine: &Engine,
    q: &JourneyMatrixRequest,
    file: &mut File,
    format: TableFormat,
) -> io::Result<ExportSummary> {
    let mut summary = ExportSummary {
        format,
        rows: 0,
        nulls: 0,
    };
    let mut run = |sink: &mut dyn FnMut(Record) -> io::Result<()>| {
        engine
            .journey_matrix(q, |r| {
                for (j, &cell) in r.cells.iter().enumerate() {
                    let item = Record::new(q, r.origin, r.sample, j, cell);
                    summary.rows += 1;
                    summary.nulls += u64::from(item.values.is_none());
                    sink(item).map_err(|e| e.to_string())?;
                }
                Ok(())
            })
            .map_err(io::Error::other)
    };
    match format {
        TableFormat::Csv => {
            let mut out = BufWriter::with_capacity(64 * 1024, file);
            writeln!(
                out,
                "date,origin,sample,at_s,destination,arrive_by,status,departure_s,arrival_s,duration_s,walking_s,boardings,estimated"
            )?;
            run(&mut |record| record.csv(&mut out))?;
            out.flush()?;
        }
        #[cfg(feature = "parquet")]
        TableFormat::Parquet => {
            super::columnar::write_groups(file, typed::SCHEMA, run, typed::group)?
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

    pub(super) const SCHEMA: &str = "message journey_matrix {
        REQUIRED INT32 date;
        REQUIRED INT32 origin;
        REQUIRED INT32 sample;
        REQUIRED INT32 at_s;
        REQUIRED INT32 destination;
        REQUIRED BOOLEAN arrive_by;
        REQUIRED BINARY status (UTF8);
        OPTIONAL INT32 departure_s;
        OPTIONAL INT32 arrival_s;
        OPTIONAL INT32 duration_s;
        OPTIONAL INT32 walking_s;
        OPTIONAL INT32 boardings;
        OPTIONAL BOOLEAN estimated;
    }";

    pub(super) fn group(
        writer: &mut SerializedFileWriter<&mut File>,
        rows: &[Record],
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
        for i in 0..5 {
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
