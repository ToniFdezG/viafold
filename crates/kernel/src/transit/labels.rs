//! Block identifiers and passenger destinations in a timetable snapshot.
//! Keys are private to the text store. Compare actual text for grouping
//! and preserve the independent feed namespace of each operational block.
use super::layer::{TransitLayer, TripSchedule};
use std::collections::HashMap;
use std::num::NonZeroUsize;

/// One-based index. A missing label uses the zero niche. An explicit
/// empty string has a real index and survives serialization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Label(NonZeroUsize);

/// Adjacent UTF-8 bytes and the exclusive end of each label. Storage
/// never retains the original input buffer or hash table.
#[derive(Clone, Debug, Default)]
pub(crate) struct Labels {
    bytes: String,
    ends: Vec<usize>,
}

impl Labels {
    fn push(&mut self, value: &str) -> Label {
        self.bytes.push_str(value);
        self.ends.push(self.bytes.len());
        Label(NonZeroUsize::new(self.ends.len()).expect("just appended a label"))
    }

    fn text(&self, key: Label) -> &str {
        let i = key.0.get() - 1;
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.bytes[start..self.ends[i]]
    }

    pub(super) fn finish(&mut self) {
        self.ends.shrink_to_fit();
        self.bytes.shrink_to_fit();
    }
}

/// Temporary borrowed keys during one feed import or one graph read.
/// Clear at the bound. A later repeat may use another offset but returns
/// the same text. Production code never uses an offset as a block ID.
#[derive(Default)]
pub(super) struct Index<'a> {
    known: HashMap<&'a str, Label>,
}

impl<'a> Index<'a> {
    const MAX_KEYS: usize = 65536;

    pub(super) fn store(&mut self, labels: &mut Labels, value: Option<&'a str>) -> Option<Label> {
        let value = value?;
        if let Some(&key) = self.known.get(value) {
            return Some(key);
        }
        if self.known.len() == Self::MAX_KEYS {
            self.known.clear();
        }
        let key = labels.push(value);
        self.known.insert(value, key);
        Some(key)
    }
}

impl TransitLayer {
    pub(crate) fn headsign(&self, trip: &TripSchedule) -> Option<&str> {
        trip.headsign.map(|key| self.labels.text(key))
    }

    pub(crate) fn block_id(&self, trip: &TripSchedule) -> Option<&str> {
        trip.block_id.map(|key| self.labels.text(key))
    }
}

#[cfg(test)]
mod tests;
