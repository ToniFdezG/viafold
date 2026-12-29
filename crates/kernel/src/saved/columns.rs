//! Decode the street columns into the final arrays. Holding the entire
//! section beside the graph would duplicate most of a street-only file.
//! Slice and file loads share the same validation, including padding.
use super::io::{truncated, Le, Read};
use super::MAX_HINT;
use std::io::{self, Read as _};

const BLOCK: usize = 256 * 1024;

/// A section boundary is also a hard read limit. Only a verified file
/// extent (or an actual slice) permits an allocation ahead of the read.
pub(crate) struct Columns<'a> {
    input: io::Take<&'a mut dyn io::Read>,
    known_size: bool,
    block: Vec<u8>,
    io_error: Option<io::Error>,
}

impl Columns<'_> {
    pub(crate) fn decode<T>(
        input: &mut dyn io::Read,
        len: u64,
        known_size: bool,
        parse: impl FnOnce(&mut Columns) -> Read<T>,
    ) -> io::Result<Read<T>> {
        let mut columns = Columns {
            input: input.take(len),
            known_size,
            block: vec![0; len.min(BLOCK as u64) as usize],
            io_error: None,
        };
        let result = parse(&mut columns);
        if let Some(error) = columns.io_error {
            return Err(error);
        }
        if result.is_ok() && columns.input.limit() != 0 {
            return Ok(Err("a section is longer than its tables".into()));
        }
        Ok(result)
    }

    fn read(&mut self, n: usize) -> Read<&[u8]> {
        if n as u64 > self.input.limit() {
            return Err(truncated());
        }
        let bytes = &mut self.block[..n];
        if let Err(error) = self.input.read_exact(bytes) {
            // The caller distinguishes a truncated file from a malformed
            // section by checking the total number of payload bytes read.
            if error.kind() != io::ErrorKind::UnexpectedEof {
                self.io_error = Some(error);
            }
            return Err(truncated());
        }
        Ok(bytes)
    }

    pub(crate) fn bool(&mut self) -> Read<bool> {
        match u64::get(self.read(8)?) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("a flag that is neither 0 nor 1".into()),
        }
    }

    fn count<T: Le>(&mut self, expected: Option<(usize, &str)>) -> Read<usize> {
        let n = usize::try_from(u64::get(self.read(8)?)).map_err(|_| truncated())?;
        let bytes = n.checked_mul(T::SIZE).ok_or_else(truncated)?;
        if bytes as u64 > self.input.limit() {
            return Err(truncated());
        }
        if let Some((want, what)) = expected {
            if n != want {
                return Err(format!("{what}: {n} values for {want}"));
            }
        }
        Ok(n)
    }

    fn values<T: Le>(&mut self, n: usize, mut consume: impl FnMut(&[u8])) -> Read<()> {
        let mut left = n * T::SIZE;
        while left > 0 {
            let bytes = left.min(BLOCK);
            consume(self.read(bytes)?);
            left -= bytes;
        }
        let pad = (n * T::SIZE).wrapping_neg() & 7;
        if self.read(pad)?.iter().any(|&v| v != 0) {
            return Err("padding that is not zero".into());
        }
        Ok(())
    }

    fn collect<T: Le, U>(
        &mut self,
        expected: Option<(usize, &str)>,
        map: impl Fn(T) -> U,
    ) -> Read<Vec<U>> {
        let n = self.count::<T>(expected)?;
        let mut out = Vec::new();
        if self.known_size {
            let hint = n.min(MAX_HINT as usize / std::mem::size_of::<U>());
            out.try_reserve_exact(hint)
                .map_err(|_| "street table exceeds available memory".to_owned())?;
        }
        self.values::<T>(n, |bytes| {
            out.extend(bytes.chunks_exact(T::SIZE).map(T::get).map(&map));
        })?;
        Ok(out)
    }

    pub(crate) fn vec<T: Le>(&mut self) -> Read<Vec<T>> {
        self.collect(None, std::convert::identity)
    }

    pub(crate) fn vec_of<T: Le>(&mut self, n: usize, what: &str) -> Read<Vec<T>> {
        self.collect(Some((n, what)), std::convert::identity)
    }

    /// Stream a matching column over already allocated rows. The
    /// length, section boundary and padding checks apply to both reads.
    pub(crate) fn zip<T: Le, U>(
        &mut self,
        rows: &mut [U],
        what: &str,
        mut store: impl FnMut(&mut U, T),
    ) -> Read<()> {
        let n = self.count::<T>(Some((rows.len(), what)))?;
        let mut rest = rows.iter_mut();
        self.values::<T>(n, |bytes| {
            for (raw, row) in bytes.chunks_exact(T::SIZE).zip(rest.by_ref()) {
                store(row, T::get(raw));
            }
        })
    }

    /// The two columns are stored consecutively. Write the second in place.
    pub(crate) fn pairs<T: Le + Default>(
        &mut self,
        expected: Option<usize>,
        what: &str,
    ) -> Read<Vec<(T, T)>> {
        let mut pairs = self.collect(expected.map(|n| (n, what)), |first| (first, T::default()))?;
        self.zip(&mut pairs, what, |pair, second| pair.1 = second)?;
        Ok(pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::io::Sink;

    fn encode(write: impl FnOnce(&mut Sink)) -> Vec<u8> {
        let mut bytes = vec![];
        let mut append = |chunk: &[u8]| {
            bytes.extend_from_slice(chunk);
            Ok(())
        };
        let mut out = Sink::to(&mut append);
        write(&mut out);
        out.finish().unwrap();
        bytes
    }

    #[test]
    fn pairs_keep_the_first_and_last_item_of_every_block() {
        let n = 2 * BLOCK / i32::SIZE + 3;
        let values = encode(|out| {
            out.column(n, (0..n).map(|i| i as i32));
            out.column(n, (0..n).map(|i| -(i as i32)));
        });
        for known in [false, true] {
            let pairs: Vec<(i32, i32)> =
                Columns::decode(&mut values.as_slice(), values.len() as u64, known, |c| {
                    c.pairs(Some(n), "edges")
                })
                .unwrap()
                .unwrap();
            assert_eq!(pairs.len(), n);
            for (i, p) in pairs.into_iter().enumerate() {
                assert_eq!(p, (i as i32, -(i as i32)));
            }
        }
    }

    #[test]
    fn reject_malformed_columns_without_touching_a_following_section() {
        let mut bytes = encode(|out| out.vec(&[1_u8, 2, 3]));
        let len = bytes.len() as u64;
        bytes.push(71);
        let parse = |c: &mut Columns| c.vec::<u8>();
        for (index, value) in [(0, 40), (13, 1)] {
            let mut bad = bytes.clone();
            bad[index] = value;
            let mut src = bad.as_slice();
            assert!(Columns::decode(&mut src, len, true, parse)
                .unwrap()
                .is_err());
            assert_eq!(src.last(), Some(&71));
        }
        let mut src = bytes.as_slice();
        assert_eq!(
            Columns::decode(&mut src, len, true, parse)
                .unwrap()
                .unwrap(),
            [1, 2, 3]
        );
        assert_eq!(src, &[71]);
        let bad = encode(|out| {
            out.vec(&[1_i32]);
            out.vec(&[2_i32, 3])
        });
        assert!(
            Columns::decode(&mut bad.as_slice(), bad.len() as u64, true, |c| c
                .pairs::<i32>(None, "geom"))
            .unwrap()
            .is_err()
        );
    }
}
