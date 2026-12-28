//! Ordered pages of borrowed stops and lines. Retain at most the
//! requested number of distinct keys while scanning the snapshot.
mod routes;
mod spatial;
mod stops;
pub use routes::{CatalogueRoute, Routes, RoutesRequest};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;
pub use stops::{CatalogueStop, Near, Stops, StopsRequest};

/// Last row of a non-final page. Pass it as `after` with unchanged
/// filters and the same graph snapshot to resume strictly after it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogueCursor {
    pub feed: String,
    pub id: String,
}

impl CatalogueCursor {
    fn key(&self, distance: f64) -> Key<'_> {
        Key(distance, &self.feed, &self.id)
    }
}

#[derive(Clone, Copy)]
struct Key<'a>(f64, &'a str, &'a str);

impl Ord for Key<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .total_cmp(&other.0)
            .then_with(|| self.1.cmp(other.1))
            .then_with(|| self.2.cmp(other.2))
    }
}
impl PartialOrd for Key<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Key<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Key<'_> {}

struct Page<'a, T> {
    rows: BTreeMap<Key<'a>, T>,
    limit: usize,
    more: bool,
}

impl<'a, T> Page<'a, T> {
    fn new(max: Option<usize>) -> Result<Self, String> {
        let limit = max.unwrap_or(100);
        if !(1..=4096).contains(&limit) {
            return Err("max_results must be in 1..=4096".into());
        }
        Ok(Self {
            rows: BTreeMap::new(),
            limit,
            more: false,
        })
    }

    /// The cutoff can only move towards smaller keys. No discarded
    /// row can re-enter a page when another pattern of its line appears.
    fn keep(&mut self, key: Key<'a>, value: T, merge: impl FnOnce(&mut T, T)) {
        if let Some(row) = self.rows.get_mut(&key) {
            merge(row, value);
            return;
        }
        if self.rows.len() == self.limit {
            self.more = true;
            if self.rows.last_key_value().is_some_and(|(k, _)| *k < key) {
                return;
            }
            self.rows.pop_last();
        }
        self.rows.insert(key, value);
    }

    fn finish(self) -> (Vec<T>, Option<CatalogueCursor>) {
        let next = self
            .rows
            .last_key_value()
            .filter(|_| self.more)
            .map(|(k, _)| CatalogueCursor {
                feed: k.1.to_owned(),
                id: k.2.to_owned(),
            });
        (self.rows.into_values().collect(), next)
    }
}

struct Filter<'a> {
    feed: Option<&'a str>,
    id: Option<&'a str>,
    needle: Option<String>,
    after: Option<Key<'a>>,
    seen: bool,
}
impl<'a> Filter<'a> {
    fn new(
        feed: Option<&'a str>,
        id: Option<&'a str>,
        related: Option<&str>,
        text: Option<&str>,
        after: Option<&'a CatalogueCursor>,
    ) -> Result<Self, String> {
        if [
            feed,
            id,
            related,
            text,
            after.map(|k| k.feed.as_str()),
            after.map(|k| k.id.as_str()),
        ]
        .into_iter()
        .flatten()
        .any(|v| v.trim().is_empty())
        {
            return Err("catalogue filters and cursor identifiers cannot be blank".into());
        }
        if feed.is_none() && (id.is_some() || related.is_some()) {
            return Err("a feed is required for a local identifier".into());
        }
        if after.is_some_and(|k| feed.is_some_and(|f| f != k.feed)) {
            return Err("cursor and query feeds disagree".into());
        }
        Ok(Self {
            feed,
            id,
            needle: text.map(|s| s.trim().to_lowercase()),
            after: after.map(|a| a.key(0.0)),
            seen: after.is_none(),
        })
    }
    /// Recompute proximity from the same graph so an echoed rounded
    /// distance cannot skip or repeat a row. Check the anchor against
    /// every filter during the scan, including date and permissions.
    fn set_distance(&mut self, distance: f64) {
        if let Some(key) = &mut self.after {
            key.0 = distance;
        }
    }

    fn accepts(&mut self, key: Key<'_>, names: &[Option<&str>]) -> bool {
        let Key(_, feed, id) = key;
        if self.after.is_some_and(|k| key < k)
            || self.feed.is_some_and(|f| f != feed)
            || self.id.is_some_and(|i| i != id)
        {
            return false;
        }
        if let Some(q) = &self.needle
            && !std::iter::once(id)
                .chain(names.iter().copied().flatten())
                .any(|s| s.to_lowercase().contains(q))
        {
            return false;
        }
        if self.after == Some(key) {
            self.seen = true;
            return false;
        }
        true
    }

    fn check_cursor(&self) -> Result<(), String> {
        if self.seen {
            Ok(())
        } else {
            Err("cursor does not match this catalogue query".into())
        }
    }
}
