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
    pub(crate) fn offsets(&mut self, n: usize, what: &str) -> Read<Offsets> {
        let v: Vec<u64> = self.vec()?;
        if v.len() != n.wrapping_add(1) {
            return Err(format!(
                "{what}: offsets of {} lists for {n}",
                v.len().max(1) - 1
            ));
        }
        if v[0] != 0 || v.windows(2).any(|w| w[0] > w[1]) {
            return Err(format!("{what}: offsets out of order"));
        }
        if usize::try_from(v[n]).is_err() {
            return Err(truncated());
        }
        Ok(Offsets(v))
    }

    /// The offsets of lists whose number is whatever the file says.
    pub(crate) fn offsets_any(&mut self, what: &str) -> Read<Offsets> {
        let v: Vec<u64> = self.vec()?;
        if v.is_empty() {
            return Err(format!("{what}: no offsets"));
        }
        if v[0] != 0 || v.windows(2).any(|w| w[0] > w[1]) {
            return Err(format!("{what}: offsets out of order"));
        }
        if usize::try_from(v[v.len() - 1]).is_err() {
            return Err(truncated());
        }
        Ok(Offsets(v))
    }

    /// `n` texts.
    pub(crate) fn strings(&mut self, n: usize, what: &str) -> Read<Vec<String>> {
        let off = self.offsets(n, what)?;
        self.strings_at(&off, what)
    }

    /// Texts, as many as the file says.
    pub(crate) fn strings_any(&mut self, what: &str) -> Read<Vec<String>> {
        let off = self.offsets_any(what)?;
        self.strings_at(&off, what)
    }

    fn strings_at(&mut self, off: &Offsets, what: &str) -> Read<Vec<String>> {
        let total = self.count(1)?;
        if total != off.total() {
            return Err(format!("{what}: {total} bytes of text for {}", off.total()));
        }
        let bytes = self.take(total)?;
        self.skip_pad()?;
        // one check of the whole text, then of each cut
        let text =
            std::str::from_utf8(bytes).map_err(|_| format!("{what}: text that is not UTF-8"))?;
        let mut out = Vec::with_capacity(off.n());
        for i in 0..off.n() {
            let r = off.range(i);
            let s = text
                .get(r)
                .ok_or_else(|| format!("{what}: text cut inside a character"))?;
            out.push(s.to_string());
        }
        Ok(out)
    }

    pub(crate) fn opt_strings(&mut self, n: usize, what: &str) -> Read<Vec<Option<String>>> {
        let there = self.bools(n, what)?;
        let texts = self.strings(n, what)?;
        there
            .into_iter()
            .zip(texts)
            .map(|(there, t)| match (there, t.is_empty()) {
                (true, _) => Ok(Some(t)),
                (false, true) => Ok(None),
                (false, false) => Err(format!("{what}: a text for an absent value")),
            })
            .collect()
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

/// Checked offsets of lists laid end to end.
pub(crate) struct Offsets(Vec<u64>);

impl Offsets {
    /// Number of lists.
    pub(crate) fn n(&self) -> usize {
        self.0.len() - 1
    }

    /// Items in all the lists.
    pub(crate) fn total(&self) -> usize {
        self.0[self.0.len() - 1] as usize
    }

    /// The items of list `i`.
    pub(crate) fn range(&self, i: usize) -> std::ops::Range<usize> {
        self.0[i] as usize..self.0[i + 1] as usize
    }
}

/// An error unless every value of `v` is below `bound`.
pub(crate) fn all_below(v: &[u32], bound: usize, what: &str) -> Read<()> {
    match v.iter().find(|&&x| x as usize >= bound) {
        None => Ok(()),
        Some(x) => Err(format!("{what}: index {x} of {bound}")),
    }
}
