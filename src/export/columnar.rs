//! Apache Parquet using the native typed column API. Only a group of
//! records, one column and the writer's buffers and metadata are retained.
use super::{Measure, Row, Schema, Sink};
use parquet::{
    basic::{Compression, Encoding},
    data_type::{BoolType, DataType, DoubleType, Int32Type},
    errors::{ParquetError, Result},
    file::{
        properties::{EnabledStatistics, WriterProperties},
        writer::{SerializedFileWriter, SerializedRowGroupWriter},
    },
    schema::parser::parse_message_type,
};
use std::fs::File;
use std::io;

// Enough rows to compress runs of origins, bounded independently of OD size.
const GROUP: usize = 16_384;
const PREFIX: &str = "message viafold {
    REQUIRED INT32 date;
    REQUIRED INT32 sample;
    REQUIRED INT32 departure_s;
    REQUIRED INT32 origin;
    REQUIRED INT32 percentile;
    REQUIRED BOOLEAN network_has_frequencies;";
const MATRIX: &str = "REQUIRED INT32 destination; OPTIONAL INT32 minutes; }";
const SCORE: &str =
    "REQUIRED INT32 opportunity; REQUIRED INT32 cutoff_minutes; OPTIONAL DOUBLE value; }";

pub(super) fn parquet(
    file: &mut File,
    schema: Schema,
    run: impl for<'a> FnOnce(&'a mut Sink<'a>) -> io::Result<()>,
) -> io::Result<()> {
    let source = format!("{PREFIX} {}", if schema.matrix { MATRIX } else { SCORE });
    write_groups(file, &source, run, |writer, rows| {
        group(writer, schema, rows)
    })
}

pub(super) fn write_groups<T>(
    file: &mut File,
    source: &str,
    run: impl for<'a> FnOnce(&'a mut Sink<'a, T>) -> io::Result<()>,
    write: impl Fn(&mut SerializedFileWriter<&mut File>, &[T]) -> Result<()>,
) -> io::Result<()> {
    let fields = parse_message_type(source).map_err(io::Error::other)?;
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .set_statistics_enabled(EnabledStatistics::Chunk)
        .set_data_page_row_count_limit(GROUP)
        // Destination IDs increase by one across a row. A full dictionary
        // would duplicate this high-cardinality column in each group.
        .set_column_dictionary_enabled("destination".into(), false)
        .set_column_encoding("destination".into(), Encoding::DELTA_BINARY_PACKED)
        .set_column_dictionary_enabled("value".into(), false)
        .build();
    let mut writer =
        SerializedFileWriter::new(file, fields.into(), props.into()).map_err(io::Error::other)?;
    let mut rows = Vec::new();
    run(&mut |record| {
        rows.push(record);
        if rows.len() == GROUP {
            write(&mut writer, &rows).map_err(io::Error::other)?;
            rows.clear();
        }
        Ok(())
    })?;
    if !rows.is_empty() {
        write(&mut writer, &rows).map_err(io::Error::other)?;
    }
    writer.close().map_err(io::Error::other)?;
    Ok(())
}

pub(super) fn column<T: DataType>(
    group: &mut SerializedRowGroupWriter<'_, &mut File>,
    values: &[T::T],
    levels: Option<&[i16]>,
) -> Result<()> {
    let mut col = group
        .next_column()?
        .ok_or_else(|| ParquetError::General("missing table column".into()))?;
    let written = col.typed::<T>().write_batch(values, levels, None)?;
    if written != values.len() {
        return Err(ParquetError::General("incomplete table column".into()));
    }
    col.close()
}

fn group(writer: &mut SerializedFileWriter<&mut File>, schema: Schema, rows: &[Row]) -> Result<()> {
    let mut g = writer.next_row_group()?;
    let mut ints = vec![schema.date; rows.len()];
    column::<Int32Type>(&mut g, &ints, None)?;
    let axes: [fn(&Row) -> i32; 4] = [
        |r| r.sample,
        |r| r.departure_s,
        |r| r.origin,
        |r| r.percentile,
    ];
    for axis in axes {
        ints.clear();
        ints.extend(rows.iter().map(axis));
        column::<Int32Type>(&mut g, &ints, None)?;
    }
    column::<BoolType>(&mut g, &vec![schema.frequencies; rows.len()], None)?;
    ints.clear();
    ints.extend(rows.iter().map(|r| r.index));
    column::<Int32Type>(&mut g, &ints, None)?;

    // Definition levels carry the null mask. Physical buffers contain
    // present values only, including legitimate zeros.
    let present: Vec<_> = rows
        .iter()
        .map(|r| i16::from(!r.measure.missing()))
        .collect();
    ints.clear();
    if schema.matrix {
        for r in rows {
            if let Measure::Minutes(Some(m)) = r.measure {
                ints.push(m as i32);
            }
        }
        column::<Int32Type>(&mut g, &ints, Some(&present))?;
    } else {
        let mut scores = Vec::with_capacity(rows.len());
        for r in rows {
            if let Measure::Score { cutoff, value } = r.measure {
                ints.push(cutoff);
                scores.extend(value);
            }
        }
        column::<Int32Type>(&mut g, &ints, None)?;
        column::<DoubleType>(&mut g, &scores, Some(&present))?;
    }
    check_group(g, rows.len())
}

pub(super) fn check_group(g: SerializedRowGroupWriter<'_, &mut File>, n: usize) -> Result<()> {
    let metadata = g.close()?;
    if metadata.num_rows() != n as i64 {
        return Err(ParquetError::General("incomplete row group".into()));
    }
    Ok(())
}
