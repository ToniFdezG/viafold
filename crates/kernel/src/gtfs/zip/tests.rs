use super::*;
use crate::gtfs::feed::{Feed, RowSource};
use std::path::Path;

#[test]
fn stored_and_deflated_blocks_retain_history_and_enforce_exact_sizes() {
    use miniz_oxide::deflate::compress_to_vec;
    let mut bytes = vec![0_u8; 30];
    bytes[..4].copy_from_slice(b"PK\x03\x04");
    let mut archive =
        Archive::from_bytes(&include_bytes!("../../../../../tests/fixtures/ordered.zip")[..])
            .unwrap();
    let mut entry = archive.entries[0].clone();
    entry.local_header_offset = 0;
    entry.flags = 0;

    let mut seed = 41_u32;
    let source: Vec<u8> = (0..32_000)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        })
        .collect();
    let data = source.repeat(14);
    for size in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, data.len()] {
        let input = &data[..size];
        for method in [0, 8] {
            let payload = if method == 0 {
                input.to_vec()
            } else {
                compress_to_vec(input, 3)
            };
            let mut file = bytes.clone();
            file.extend_from_slice(&payload);
            archive.bytes = Cow::Owned(file);
            entry.method = method;
            entry.compressed_size = payload.len() as u64;
            entry.uncompressed_size = size as u64;
            let mut seen = 0;
            archive
                .visit(&entry, |chunk| {
                    assert!(chunk.len() <= BLOCK);
                    assert_eq!(chunk, &input[seen..seen + chunk.len()]);
                    seen += chunk.len();
                })
                .unwrap();
            assert_eq!(seen, size);
            let mut bad = entry.clone();
            bad.uncompressed_size += 1;
            assert!(archive.read(&bad).is_err());
            if size > 0 {
                bad.uncompressed_size -= 2;
                let mut delivered = 0;
                assert!(archive
                    .visit(&bad, |chunk| delivered += chunk.len())
                    .is_err());
                assert!(delivered < size);
                bad.uncompressed_size = size as u64;
                bad.compressed_size -= 1;
                assert!(archive.read(&bad).is_err());
            }
        }
    }
}

#[test]
fn deflate_cannot_refer_to_output_before_the_first_byte() {
    let archive =
        Archive::from_bytes(&include_bytes!("../../../../../tests/fixtures/ordered.zip")[..])
            .unwrap();
    let mut entry = archive.entries[0].clone();
    entry.uncompressed_size = 3;
    // Final fixed block, length 3, distance 1, end of block.
    assert!(inflate(&entry, &[0x03, 0x02, 0x00], |_| panic!(
        "invalid backreference"
    ))
    .is_err());
}

#[test]
fn oversized_zip64_claims_fail_without_overflow() {
    let bytes = &include_bytes!("../../../../../tests/fixtures/ordered.zip")[..];
    let archive = Archive::from_bytes(bytes).unwrap();
    let mut entry = archive.entries[0].clone();
    entry.method = 8;
    entry.compressed_size = u64::MAX - 1;
    assert!(archive.read(&entry).is_err());
}

#[test]
fn tables_compiled_by_the_validator_still_count_toward_archive_limits() {
    let bytes = &include_bytes!("../../../../../tests/fixtures/ordered.zip")[..];
    let archive = Archive::from_bytes(bytes).unwrap();
    let total: u64 = archive.entries.iter().map(|e| e.uncompressed_size).sum();
    let largest = archive
        .entries
        .iter()
        .map(|e| e.uncompressed_size)
        .max()
        .unwrap();
    let name = Path::new("case.zip");
    for rows in [RowSource::Direct, RowSource::Validated] {
        let limits = Limits {
            max_total: total,
            max_entry: largest,
        };
        assert!(Feed::read_zip(name, bytes, limits, rows).is_ok());
        let total_limit = Limits {
            max_total: total - 1,
            ..limits
        };
        assert!(Feed::read_zip(name, bytes, total_limit, rows).is_err());
        let entry_limit = Limits {
            max_entry: largest - 1,
            ..limits
        };
        assert!(Feed::read_zip(name, bytes, entry_limit, rows).is_err());
    }
}

fn csv_archive(data: &[u8]) -> (Archive<'static>, Entry) {
    let mut buffer = vec![0; 30];
    buffer[..4].copy_from_slice(b"PK\x03\x04");
    buffer.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(data, 3));
    let entry = Entry {
        name: "stops.txt".into(),
        method: 8,
        flags: 0,
        compressed_size: (buffer.len() - 30) as u64,
        uncompressed_size: data.len() as u64,
        local_header_offset: 0,
    };
    (
        Archive {
            bytes: Cow::Owned(buffer),
            entries: vec![entry.clone()],
            limits: Limits::default(),
            used: std::cell::Cell::new(0),
        },
        entry,
    )
}

#[test]
fn archive_failure_takes_precedence_over_a_bad_csv_prefix() {
    use crate::gtfs::csv::{for_each_row, CsvError, ReadError};
    let mut input = b"header\n".to_vec();
    input.resize(BLOCK - 2, b'x');
    input.push(b'\n');
    input.resize(BLOCK * 3, b'a');
    let (a, mut e) = csv_archive(&input);
    assert!(matches!(
        for_each_row(&a, &e, |_, _, _| unreachable!()),
        Err(ReadError::Csv(CsvError::FieldTooLong {
            line: 2,
            column: 1
        }))
    ));
    e.compressed_size -= 1;
    assert!(matches!(
        for_each_row(&a, &e, |_, _, _| unreachable!()),
        Err(ReadError::Zip(_))
    ));
}

#[test]
fn strips_the_initial_bom_only_and_finds_the_last_duplicate_header() {
    let (a, e) = csv_archive("\u{feff}id,name,name\r\n1,old,\u{feff}mark".as_bytes());
    let mut count = 0;
    let result = crate::gtfs::csv::for_each_row(&a, &e, |h, line, row| {
        assert_eq!(line, 2);
        assert_eq!(row.get(h.col("id")), "1");
        assert_eq!(row.get(h.col("name")), "\u{feff}mark");
        count += 1;
    });
    assert!(matches!(result, Ok(Some(_))));
    assert_eq!(count, 1);
}
