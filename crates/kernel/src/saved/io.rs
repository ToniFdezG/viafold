// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The primitives of the saved-network format: a buffer the tables of a
//! section are written to, a reader that checks every length against the
//! bytes left, and the checksum.
//!
//! Everything is little-endian, whatever the machine (numbers go through
//! `to_le_bytes` / `from_le_bytes`, which compile to plain copies on
//! little-endian targets and swap the bytes on big-endian ones). Every
//! item starts at a multiple of 8 bytes from the start of its section,
//! and so, with the 64-byte header and the 16-byte section headers, of
//! the file.

/// Why a saved network cannot be read, as a phrase for the error message.
pub(crate) type Bad = String;
/// The result of reading part of a saved network.
pub(crate) type Read<T> = Result<T, Bad>;

/// 64-bit FNV-1a over the 8-byte little-endian words of the data (every
/// part of a file is a whole number of words). Each step is a bijection
/// of the state, so two inputs that differ in a single word never have
/// the same checksum.
#[derive(Clone, Copy)]
pub(crate) struct Checksum(u64);

impl Checksum {
    pub(crate) fn new() -> Self {
        Checksum(0xcbf2_9ce4_8422_2325)
    }

    /// Add `bytes`, whose length is a multiple of 8.
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        debug_assert_eq!(bytes.len() % 8, 0);
        let mut h = self.0;
        for w in bytes.chunks_exact(8) {
            let w = u64::from_le_bytes(w.try_into().expect("8 bytes"));
            h = (h ^ w).wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
    }

    pub(crate) fn value(self) -> u64 {
        // spread the high bits, which the multiplications never bring down
        self.0 ^ (self.0 >> 32)
    }
}

/// A number stored in a fixed number of little-endian bytes.
pub(crate) trait Le: Copy {
    const SIZE: usize;
    fn put(self, to: &mut [u8]);
    fn get(from: &[u8]) -> Self;
}

macro_rules! le {
    ($($t:ty),*) => {$(
        impl Le for $t {
            const SIZE: usize = std::mem::size_of::<$t>();
            #[inline]
            fn put(self, to: &mut [u8]) {
                to.copy_from_slice(&self.to_le_bytes());
            }
            #[inline]
            fn get(from: &[u8]) -> Self {
                <$t>::from_le_bytes(from.try_into().expect("the size of the type"))
            }
        }
    )*};
}
le!(u8, i8, i16, u32, i32, u64, i64, f32, f64);

/// Where the bytes of a section go: called with a whole number of
/// words at a time.
pub(crate) type Out<'a> = &'a mut dyn FnMut(&[u8]) -> std::io::Result<()>;

/// The body of a section being written. The tables are handed on a
/// block at a time ([`BLOCK`] bytes or so), so that the largest table of
/// a network is never held whole as bytes besides the network itself.
pub(crate) struct Sink<'a> {
    buf: Vec<u8>,
    /// Bytes handed on so far.
    passed: u64,
    /// Where they go; `None` keeps them all in `buf`.
    out: Option<Out<'a>>,
    /// The first error of `out`, after which nothing more is handed on.
    error: Option<std::io::Error>,
}

/// Bytes gathered before they are handed on.
const BLOCK: usize = 1 << 20;

impl Default for Sink<'_> {
    /// A sink that keeps its bytes ([`Sink::into_bytes`]).
    fn default() -> Self {
        Sink {
            buf: Vec::new(),
            passed: 0,
            out: None,
            error: None,
        }
    }
}

impl<'a> Sink<'a> {
    /// A sink that hands its bytes on to `out`.
    pub(crate) fn to(out: Out<'a>) -> Self {
        Sink {
            buf: Vec::new(),
            passed: 0,
            out: Some(out),
            error: None,
        }
    }

    /// Hand on what is left; the length of the section, or the first
    /// error of the output.
    pub(crate) fn finish(mut self) -> std::io::Result<u64> {
        self.pass(0);
        match self.error {
            Some(e) => Err(e),
            None => Ok(self.passed + self.buf.len() as u64),
        }
    }

    /// Hand the buffer on once it holds `at_least` bytes (always a whole
    /// number of words when this is called).
    fn pass(&mut self, at_least: usize) {
        if self.buf.len() < at_least.max(1) {
            return;
        }
        if let Some(out) = self.out.as_mut() {
            debug_assert_eq!(self.buf.len() % 8, 0);
            if self.error.is_none() {
                self.error = out(&self.buf).err();
            }
            self.passed += self.buf.len() as u64;
            self.buf.clear();
        }
    }

    fn pad(&mut self) {
        let n = self.buf.len().next_multiple_of(8);
        self.buf.resize(n, 0);
        self.pass(BLOCK);
    }

    pub(crate) fn u64(&mut self, x: u64) {
        self.buf.extend_from_slice(&x.to_le_bytes());
    }

    pub(crate) fn len(&mut self, n: usize) {
        self.u64(n as u64);
    }

    pub(crate) fn i64(&mut self, x: i64) {
        self.buf.extend_from_slice(&x.to_le_bytes());
    }

    pub(crate) fn bool(&mut self, x: bool) {
        self.u64(u64::from(x));
    }

    /// A vector of numbers: its length, then its values in bulk.
    pub(crate) fn vec<T: Le>(&mut self, v: &[T]) {
        self.column(v.len(), v.iter().copied());
    }

    /// A vector of `n` numbers computed one by one.
    pub(crate) fn column<T: Le>(&mut self, n: usize, mut values: impl Iterator<Item = T>) {
        self.len(n);
        // a whole number of words per block, whatever the size of a value
        let per_block = BLOCK / 8;
        let mut left = n;
        while left > 0 {
            let now = left.min(per_block);
            let start = self.buf.len();
            self.buf.resize(start + now * T::SIZE, 0);
            let mut written = 0;
            for (to, x) in self.buf[start..]
                .chunks_exact_mut(T::SIZE)
                .zip(values.by_ref())
            {
                x.put(to);
                written += 1;
            }
            assert_eq!(written, now, "a column shorter than announced");
            left -= now;
            if left > 0 {
                self.pass(BLOCK);
            }
        }
        self.pad();
    }

    pub(crate) fn bools(&mut self, n: usize, values: impl Iterator<Item = bool>) {
        self.column(n, values.map(u8::from));
    }

    /// The offsets of `n` lists laid end to end: `n + 1` numbers, from 0
    /// to their total length.
    pub(crate) fn offsets(&mut self, n: usize, lengths: impl Iterator<Item = usize>) {
        let mut at = 0u64;
        let ends = lengths.map(|l| {
            at += l as u64;
            at
        });
        self.column(n + 1, std::iter::once(0u64).chain(ends));
    }

    /// Texts: their offsets, then their UTF-8 bytes end to end.
    pub(crate) fn strings<'s>(&mut self, n: usize, texts: impl Iterator<Item = &'s str> + Clone) {
        self.offsets(n, texts.clone().map(str::len));
        let total = texts.clone().map(str::len).sum();
        self.column(total, texts.flat_map(str::bytes));
    }

    /// Texts that may be absent: which are there, then those.
    pub(crate) fn opt_strings<'s>(
        &mut self,
        n: usize,
        texts: impl Iterator<Item = Option<&'s str>> + Clone,
    ) {
        self.bools(n, texts.clone().map(|t| t.is_some()));
        self.strings(n, texts.map(|t| t.unwrap_or("")));
    }
}

/// The body of a section being read. Nothing is allocated from a length
/// that the bytes left do not cover.
pub(crate) struct Source<'a> {
    buf: &'a [u8],
    pos: usize,
}

pub(super) fn truncated() -> Bad {
    "a table ends before its announced length".to_string()
}

impl<'a> Source<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Source { buf, pos: 0 }
    }

    /// An error unless the whole section was read.
    pub(crate) fn end(&self) -> Read<()> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err("a section is longer than its tables".to_string())
        }
    }

    fn take(&mut self, n: usize) -> Read<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(truncated)?;
        let s = self.buf.get(self.pos..end).ok_or_else(truncated)?;
        self.pos = end;
        Ok(s)
    }

    fn skip_pad(&mut self) -> Read<()> {
        let n = self.pos.next_multiple_of(8) - self.pos;
        if self.take(n)?.iter().any(|&b| b != 0) {
            return Err("padding that is not zero".to_string());
        }
        Ok(())
    }

    pub(crate) fn u64(&mut self) -> Read<u64> {
        Ok(u64::get(self.take(8)?))
    }

    pub(crate) fn i64(&mut self) -> Read<i64> {
        Ok(i64::get(self.take(8)?))
    }

    pub(crate) fn bool(&mut self) -> Read<bool> {
        match self.u64()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("a flag that is neither 0 nor 1".to_string()),
        }
    }

    /// A count of items of `size` bytes each, which the bytes left cover.
    fn count(&mut self, size: usize) -> Read<usize> {
        let n = usize::try_from(self.u64()?).map_err(|_| truncated())?;
        let bytes = n.checked_mul(size).ok_or_else(truncated)?;
        if bytes > self.buf.len() - self.pos {
            return Err(truncated());
        }
        Ok(n)
    }

    /// A vector of numbers, of any length.
    pub(crate) fn vec<T: Le>(&mut self) -> Read<Vec<T>> {
        let n = self.count(T::SIZE)?;
        let bytes = self.take(n * T::SIZE)?;
        let v = bytes.chunks_exact(T::SIZE).map(T::get).collect();
        self.skip_pad()?;
        Ok(v)
    }

    /// A table of `n` numbers left where it is, to read one by one
    /// (for the large tables that are not kept as plain vectors, so that
    /// no copy of them is made on the way).
    pub(crate) fn column<T: Le>(&mut self, n: usize, what: &str) -> Read<Column<'a, T>> {
        let found = self.count(T::SIZE)?;
        if found != n {
            return Err(format!("{what}: {found} values for {n}"));
        }
        let bytes = self.take(n * T::SIZE)?;
        self.skip_pad()?;
        Ok(Column(bytes, std::marker::PhantomData))
    }

    /// A vector of numbers that must have `n` of them; `what` names it in
    /// the error.
    pub(crate) fn vec_of<T: Le>(&mut self, n: usize, what: &str) -> Read<Vec<T>> {
        let v = self.vec()?;
        if v.len() != n {
            return Err(format!("{what}: {} values for {n}", v.len()));
        }
        Ok(v)
    }

    pub(crate) fn bools(&mut self, n: usize, what: &str) -> Read<Vec<bool>> {
        let v: Vec<u8> = self.vec_of(n, what)?;
        if v.iter().any(|&b| b > 1) {
            return Err(format!("{what}: a flag that is neither 0 nor 1"));
        }
        Ok(v.into_iter().map(|b| b != 0).collect())
    }

    /// The offsets of `n` lists that together hold `total` items (see
    /// [`Sink::offsets`]): `n + 1` numbers from 0 to `total`, never
    /// decreasing.
    pub(crate) fn offsets(&mut self, n: usize, what: &str) -> Read<Offsets<'a>> {
        self.read_offsets(Some(n), what)
    }

    /// The offsets of lists whose number is whatever the file says.
    pub(crate) fn offsets_any(&mut self, what: &str) -> Read<Offsets<'a>> {
        self.read_offsets(None, what)
    }

    fn read_offsets(&mut self, expected: Option<usize>, what: &str) -> Read<Offsets<'a>> {
        let count = self.count(u64::SIZE)?;
        let n = count
            .checked_sub(1)
            .ok_or_else(|| format!("{what}: no offsets"))?;
        if let Some(want) = expected {
            if n != want {
                return Err(format!("{what}: offsets of {n} lists for {want}"));
            }
        }
        // The size check above covers every word, including the final offset.
        // Borrow byte arrays even if the caller's section is unaligned.
        let (words, tail) = self.take(count * u64::SIZE)?.as_chunks::<8>();
        debug_assert!(tail.is_empty());
        self.skip_pad()?;
        if words[0] != [0; 8] || !words.iter().copied().map(u64::from_le_bytes).is_sorted() {
            return Err(format!("{what}: offsets out of order"));
        }
        usize::try_from(u64::from_le_bytes(words[n])).map_err(|_| truncated())?;
        Ok(Offsets(words))
    }

    /// One UTF-8 column, validated before the first borrowed view escapes.
    pub(crate) fn texts(&mut self, n: usize, what: &str) -> Read<Texts<'a>> {
        let off = self.offsets(n, what)?;
        self.texts_at(off, what)
    }

    fn texts_at(&mut self, off: Offsets<'a>, what: &str) -> Read<Texts<'a>> {
        let total = self.count(1)?;
        if total != off.total() {
            return Err(format!("{what}: {total} bytes of text for {}", off.total()));
        }
        let bytes = self.take(total)?;
        self.skip_pad()?;
        let text =
            std::str::from_utf8(bytes).map_err(|_| format!("{what}: text that is not UTF-8"))?;
        // Offsets already start at zero, never decrease and end at
        // text.len(). Only the internal cuts can split a code point.
        if (1..off.n()).any(|i| !text.is_char_boundary(off.range(i).start)) {
            return Err(format!("{what}: text cut inside a character"));
        }
        Ok(Texts { off, text })
    }

    /// Borrow values while building the destination table. A missing
    /// value must have an empty encoded span. Present empty text is valid.
    pub(crate) fn optional_texts(&mut self, n: usize, what: &str) -> Read<OptionalTexts<'a>> {
        let present = self.bools(n, what)?;
        let texts = self.texts(n, what)?;
        if present
            .iter()
            .enumerate()
            .any(|(i, &yes)| !yes && !texts.off.range(i).is_empty())
        {
            return Err(format!("{what}: a text for an absent value"));
        }
        Ok(OptionalTexts { present, texts })
    }

    /// `n` owned texts.
    pub(crate) fn strings(&mut self, n: usize, what: &str) -> Read<Vec<String>> {
        Ok(self.texts(n, what)?.owned())
    }

    /// Texts, as many as the file says.
    pub(crate) fn strings_any(&mut self, what: &str) -> Read<Vec<String>> {
        let off = self.offsets_any(what)?;
        Ok(self.texts_at(off, what)?.owned())
    }

    pub(crate) fn opt_strings(&mut self, n: usize, what: &str) -> Read<Vec<Option<String>>> {
        let column = self.optional_texts(n, what)?;
        Ok((0..n).map(|i| column.get(i).map(str::to_owned)).collect())
    }

    /// Texts that may be absent, as many as the file says.
    pub(crate) fn opt_strings_any(&mut self, what: &str) -> Read<Vec<Option<String>>> {
        let there: Vec<u8> = self.vec()?;
        let n = there.len();
        // back to the flags, now that their number is known
        self.pos -= (8 + n).next_multiple_of(8);
        self.opt_strings(n, what)
    }
}

/// Checked offsets into one borrowed string. Offsets have the same
/// lifetime as this view. The UTF-8 bytes live in the source section.
pub(crate) struct Texts<'a> {
    off: Offsets<'a>,
    text: &'a str,
}

impl<'a> Texts<'a> {
    pub(crate) fn get(&self, index: usize) -> &'a str {
        &self.text[self.off.range(index)]
    }

    fn owned(&self) -> Vec<String> {
        (0..self.off.n()).map(|i| self.get(i).to_owned()).collect()
    }
}

pub(crate) struct OptionalTexts<'a> {
    present: Vec<bool>,
    texts: Texts<'a>,
}

impl<'a> OptionalTexts<'a> {
    pub(crate) fn get(&self, index: usize) -> Option<&'a str> {
        self.present[index].then(|| self.texts.get(index))
    }
}

/// A table of numbers in the bytes of its section.
pub(crate) struct Column<'a, T>(&'a [u8], std::marker::PhantomData<T>);

impl<'a, T: Le + 'a> Column<'a, T> {
    /// Compare the encoded bytes for two already checked column spans.
    pub(crate) fn same_range(&self, other: &Column<'_, T>, range: std::ops::Range<usize>) -> bool {
        let bytes = range.start * T::SIZE..range.end * T::SIZE;
        self.0[bytes.clone()] == other.0[bytes]
    }

    /// The values of `range` (which is within the table).
    pub(crate) fn slice(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = T> + 'a {
        self.0[range.start * T::SIZE..range.end * T::SIZE]
            .chunks_exact(T::SIZE)
            .map(T::get)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = T> + 'a {
        self.0.chunks_exact(T::SIZE).map(T::get)
    }
}

/// Checked little-endian list boundaries borrowed from one graph section.
/// Every boundary fits in usize because the last one does and none is larger.
pub(crate) struct Offsets<'a>(&'a [[u8; 8]]);

impl Offsets<'_> {
    /// Number of lists.
    pub(crate) fn n(&self) -> usize {
        self.0.len() - 1
    }

    fn at(&self, i: usize) -> usize {
        u64::from_le_bytes(self.0[i]) as usize
    }

    /// Items in all the lists.
    pub(crate) fn total(&self) -> usize {
        self.at(self.n())
    }

    /// The items of list `i`.
    pub(crate) fn range(&self, i: usize) -> std::ops::Range<usize> {
        self.at(i)..self.at(i + 1)
    }
}

/// An error unless every value of `v` is below `bound`.
pub(crate) fn all_below(v: &[u32], bound: usize, what: &str) -> Read<()> {
    match v.iter().find(|&&x| x as usize >= bound) {
        None => Ok(()),
        Some(x) => Err(format!("{what}: index {x} of {bound}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(put: impl FnOnce(&mut Sink)) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut drain = |block: &[u8]| {
            buf.extend_from_slice(block);
            Ok(())
        };
        let mut sink = Sink::to(&mut drain);
        put(&mut sink);
        sink.finish().unwrap();
        buf
    }

    #[test]
    fn list_offsets_preserve_empty_rows_and_check_both_counts() {
        let bytes = encode(|out| out.vec(&[0_u64, 0, 3, 5, 5]));
        let mut source = Source::new(&bytes);
        let got = source.offsets(4, "rows").unwrap();
        source.end().unwrap();
        assert_eq!(got.n(), 4);
        assert_eq!(got.total(), 5);
        assert_eq!(
            (0..got.n()).map(|i| got.range(i)).collect::<Vec<_>>(),
            [0..0, 0..3, 3..5, 5..5],
        );
        let single = encode(|out| out.vec(&[0_u64]));
        assert_eq!(Source::new(&single).offsets_any("rows").unwrap().n(), 0);
        for values in [&[][..], &[1_u64], &[0, 2, 1]] {
            let bytes = encode(|out| out.vec(values));
            assert!(Source::new(&bytes).offsets_any("rows").is_err());
            let n = values.len().saturating_sub(1);
            assert!(Source::new(&bytes).offsets(n, "rows").is_err());
        }
        let empty = encode(|out| out.vec(&[] as &[u64]));
        assert!(Source::new(&empty).offsets(usize::MAX, "rows").is_err());
        for actual in [0, 1, 3, 5, usize::MAX] {
            assert!(Source::new(&bytes).offsets(actual, "rows").is_err());
        }
        for end in 0..bytes.len() {
            assert!(Source::new(&bytes[..end]).offsets(4, "rows").is_err());
            assert!(Source::new(&bytes[..end]).offsets_any("rows").is_err());
        }
    }

    #[test]
    fn offsets_borrow_unaligned_words_and_check_large_boundaries() {
        let mut bytes = vec![255];
        bytes.extend(encode(|out| {
            out.vec(&[0_u64, 255, 256, 256, usize::MAX as u64])
        }));
        let rows = Source::new(&bytes[1..]).offsets_any("rows").unwrap();
        assert_eq!(rows.0.as_flattened().as_ptr(), bytes[9..].as_ptr());
        assert_eq!(rows.range(1), 255..256);
        assert!(rows.range(2).is_empty());
        assert_eq!(rows.total(), usize::MAX);
        let descending = encode(|out| out.vec(&[0_u64, 256, 255]));
        assert!(Source::new(&descending).offsets_any("rows").is_err());
    }

    #[test]
    fn borrowed_text_keeps_present_empty_and_missing_distinct() {
        let original = [None, Some(""), Some("駅"), Some("T:42"), Some("é")];
        let bytes = encode(|w| w.opt_strings(original.len(), original.into_iter()));
        let mut source = Source::new(&bytes);
        let c = source.optional_texts(original.len(), "labels").unwrap();
        source.end().unwrap();
        for (i, s) in original.into_iter().enumerate() {
            assert_eq!(c.get(i), s);
        }
        let owned = Source::new(&bytes).opt_strings_any("labels").unwrap();
        assert_eq!(
            owned.iter().map(Option::as_deref).collect::<Vec<_>>(),
            original
        );
        let empty = encode(|w| w.opt_strings(0, std::iter::empty()));
        assert!(Source::new(&empty)
            .opt_strings_any("empty")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn reject_invalid_presence_cuts_bytes_and_truncation_before_borrowing() {
        let input = |present: &[u8], offsets: &[u64], values: &[u8]| {
            encode(|w| {
                w.vec(present);
                w.vec(offsets);
                w.vec(values);
            })
        };
        let raw = "é".as_bytes();
        for bytes in [
            input(&[1, 2], &[0, 2, 2], raw),
            input(&[0, 1], &[0, 2, 2], raw),
            input(&[1, 1], &[0, 1, 2], raw),
            input(&[1, 1], &[0, 0, 2], &[255, 255]),
            input(&[1, 1], &[0, 2, 1], raw),
            input(&[1, 1], &[0, 2, 3], raw),
            input(&[1, 1], &[0, u64::MAX, u64::MAX], raw),
        ] {
            assert!(Source::new(&bytes).optional_texts(2, "labels").is_err());
        }
        let ok = input(&[1, 1], &[0, 2, 2], raw);
        assert!(Source::new(&ok).optional_texts(2, "labels").is_ok());
        for n in 0..ok.len() {
            assert!(Source::new(&ok[..n]).optional_texts(2, "labels").is_err());
        }
    }
}
