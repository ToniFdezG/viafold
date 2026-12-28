//! Boundary tests for the GTFS table decoder. Offsets refer to physical
//! source lines even when one quoted field spans multiple lines.
use super::*;

type Rows = Vec<(usize, Vec<String>)>;

fn read(chunks: &[&[u8]]) -> Result<(Vec<String>, Rows), CsvError> {
    let mut records = Records::new();
    let mut rows = Vec::new();
    let mut emit = |_: &Header, line: usize, row: &Row| rows.push((line, row.fields.to_vec()));
    for bytes in chunks {
        records.push(bytes, &mut emit)?;
    }
    let h = records.finish(&mut emit)?;
    Ok((h.map_or_else(Vec::new, |h| h.names), rows))
}

#[test]
fn every_split_preserves_quotes_unicode_empty_lines_and_line_numbers() {
    let data =
        "id,name,name\r\n\r\n1, \t\"A,\r\nB\"\"C\"!tail,mañana \t\r2,x\"y,🚆\n \t \n3,\t,\"end"
            .as_bytes();
    let expected = (
        vec!["id".into(), "name".into(), "name".into()],
        vec![
            (3, vec!["1".into(), "A,\r\nB\"C".into(), "mañana".into()]),
            (5, vec!["2".into(), "x\"y".into(), "🚆".into()]),
            (6, vec![String::new()]),
            (7, vec!["3".into(), String::new(), "end".into()]),
        ],
    );
    for split in 0..=data.len() {
        assert_eq!(
            read(&[&data[..split], b"", &data[split..]]).unwrap(),
            expected
        );
    }
    for width in 1..=data.len() {
        assert_eq!(
            read(&data.chunks(width).collect::<Vec<_>>()).unwrap(),
            expected
        );
    }
    assert_eq!(read(&[b"\n\r\n"]).unwrap(), (vec![], vec![]));
    assert_eq!(
        read(&[b"a,b\none,\xff,", b""]).unwrap().1,
        vec![(2, vec!["one".into(), "�".into(), "".into()])]
    );
}

#[test]
fn limits_count_utf16_units_and_original_record_lines() {
    let train = "🚆".repeat(MAX_FIELD_LEN / 2);
    let valid = train.as_bytes().chunks(101).collect::<Vec<_>>();
    let mut data: Vec<&[u8]> = vec![b"a,b\r\n\"test\n\r\n\", "];
    data.extend(valid);
    assert_eq!(read(&data).unwrap().1[0].1[1], train);
    data.push(b"a");
    assert_eq!(
        read(&data).unwrap_err(),
        CsvError::FieldTooLong { line: 2, column: 2 }
    );
    let many = vec![b','; MAX_COLUMNS];
    assert_eq!(
        read(&[b"\na\n", &many[..1000], &many[1000..]]).unwrap_err(),
        CsvError::TooManyColumns { line: 3 }
    );
}

#[test]
fn trailing_blank_suffix_is_bounded_and_only_trimmed_in_bare_fields() {
    let padding = vec![b' '; 64 * 1024];
    let mut records = Records::new();
    let mut rows = Vec::new();
    let mut save = |_: &Header, _: usize, r: &Row| rows.push(r.fields.to_vec());
    records.push(b"h\nx", &mut save).unwrap();
    for _ in 0..64 {
        records.push(&padding, &mut save).unwrap();
        assert!(records.pending.len() <= 3 * MAX_FIELD_LEN + 1);
    }
    records.finish(&mut save).unwrap();
    assert_eq!(rows, vec![vec!["x"]]);
    let blanks = vec![b'\t'; 3 * MAX_FIELD_LEN + 4];
    for parts in [[&b"h\nx"[..], &blanks, b"x"], [b"h\n\"", &blanks, b"\""]] {
        assert_eq!(
            read(&parts).unwrap_err(),
            CsvError::FieldTooLong { line: 2, column: 1 }
        );
    }
}
