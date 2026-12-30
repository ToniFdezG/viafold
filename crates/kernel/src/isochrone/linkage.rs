// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! The links of a grid's cells to the streets, kept with the network for
//! later surfaces (R5 `LinkageCache` of `LinkedPointSet`s).
//!
//! A cell's [street projection](crate::street::link::find_split)
//! depends on its centre, mode and the street layer. Speeds, times
//! and travel limits can vary between readers. Each network owns
//! its directory and invalidates it on any street change.

#[cfg(test)]
mod tests;

use super::grid::WebMercatorGrid;
use crate::completion::{wait_for_change, Completion};
use crate::street::link::{link_points, Split};
use crate::street::{Mode, StreetNetwork};
use crate::{CancelToken, RouteError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// The links of every cell of a grid, in cell order (`None` for a cell
/// that cannot be linked).
pub(crate) type Links = Arc<CellLinks>;
type CellLinks = Vec<Option<Split>>;

/// Most linkages kept (R5's `LINKAGE_CACHE_SIZE`).
const MAX_ENTRIES: usize = 9;

/// Larger arrays live only for readers of the active batch.
const MAX_BYTES: usize = 64 << 20;

/// Bytes held by the links of `n` cells.
pub(crate) fn bytes_of(n: usize) -> usize {
    n * std::mem::size_of::<Option<Split>>()
}

/// What a linkage depends on besides the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    grid: WebMercatorGrid,
    mode: Mode,
}

#[derive(Default)]
struct State {
    // Most recently used first.
    ready: Vec<(Key, Links)>,
    pending: Vec<(Key, Arc<Completion<CellLinks>>)>,
}

impl State {
    fn get(&mut self, key: Key) -> Option<Links> {
        let index = self.ready.iter().position(|e| e.0 == key)?;
        self.ready[..=index].rotate_right(1);
        Some(Arc::clone(&self.ready[0].1))
    }

    /// Return displaced links to release after unlocking.
    fn keep(&mut self, key: Key, links: Links, limit: usize) -> Vec<(Key, Links)> {
        if bytes_of(links.len()) > limit {
            return Vec::new();
        }
        self.ready.insert(0, (key, links));
        let mut bytes = 0;
        let keep = self
            .ready
            .iter()
            .take(MAX_ENTRIES)
            .take_while(|(_, row)| {
                bytes += bytes_of(row.len());
                bytes <= limit
            })
            .count();
        self.ready.split_off(keep)
    }
}

/// A network may prepare different modes or grids at the same time.
/// No wait or street search holds the lock for other completed grids.
pub(crate) struct Cache {
    limit: usize,
    state: Mutex<State>,
    space: Condvar,
}

impl Default for Cache {
    fn default() -> Self {
        Self::new(MAX_BYTES)
    }
}

impl Cache {
    fn new(limit: usize) -> Self {
        Self {
            state: Mutex::default(),
            space: Condvar::new(),
            limit,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn get_or_link(
        &self,
        key: Key,
        cancel: &CancelToken,
        link: impl FnOnce() -> Result<Links, RouteError>,
    ) -> Result<Links, RouteError> {
        let mut state = self.lock();
        loop {
            cancel.check()?;
            if let Some(links) = state.get(key) {
                return Ok(links);
            }
            if let Some((_, active)) = state.pending.iter().find(|(k, _)| *k == key) {
                // A waiting reader can use the completed array even
                // if it was too large to keep or has since been evicted.
                let task = Arc::clone(active);
                if let Some(links) = task.wait(state, cancel)? {
                    return Ok(links);
                }
                state = self.lock();
            } else if state.pending.len() < MAX_ENTRIES {
                state.pending.push((key, Arc::new(Completion::new())));
                break;
            } else {
                state = wait_for_change(&self.space, state);
            }
        }
        drop(state);
        let mut builder = Builder {
            cache: self,
            key,
            complete: None,
        };
        let links = link()?;
        cancel.check()?;
        builder.complete = Some(Arc::clone(&links));
        Ok(links)
    }
}

/// Always return the pending slot. After cancellation, an error or
/// a panic, a waiting reader can take over with its own token.
struct Builder<'a> {
    cache: &'a Cache,
    key: Key,
    complete: Option<Links>,
}

impl Drop for Builder<'_> {
    fn drop(&mut self) {
        let mut state = self.cache.lock();
        let index = state
            .pending
            .iter()
            .position(|(key, _)| *key == self.key)
            .expect("one active builder per grid");
        let was_full = state.pending.len() == MAX_ENTRIES;
        let (_, task) = state.pending.swap_remove(index);
        let removed = self
            .complete
            .as_ref()
            .map(|links| state.keep(self.key, Arc::clone(links), self.cache.limit));
        drop(state);
        task.finish(self.complete.take());
        if was_full {
            self.cache.space.notify_all();
        }
        drop(removed);
    }
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        // A cloned street layer may share completed links but never
        // depends on a builder registered on the original layer.
        let state = State {
            ready: self.lock().ready.clone(),
            pending: Vec::new(),
        };
        Self {
            state: Mutex::new(state),
            space: Condvar::new(),
            limit: self.limit,
        }
    }
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A caller can supply a blocking writer. Copy only summary fields.
        let rows: Vec<_> = self
            .lock()
            .ready
            .iter()
            .map(|(key, links)| (*key, links.len()))
            .collect();
        let mut l = f.debug_list();
        for (key, cells) in rows {
            l.entry(&format_args!(
                "{:?} at zoom {}: {} cells, {} bytes",
                key.mode,
                key.grid.zoom(),
                cells,
                bytes_of(cells)
            ));
        }
        l.finish()
    }
}

/// Get or prepare the links for this grid and mode with at most
/// `n_threads` threads. Check cancellation on a hit, while waiting
/// and during street linkage.
pub(crate) fn grid_links(
    net: &StreetNetwork,
    grid: &WebMercatorGrid,
    mode: Mode,
    n_threads: usize,
    cancel: &CancelToken,
) -> Result<Links, RouteError> {
    let key = Key { grid: *grid, mode };
    net.grid_links.get_or_link(key, cancel, || {
        link_points(
            net,
            grid.n_cells(),
            |i| grid.cell_center(i),
            mode,
            n_threads,
            cancel,
        )
        .map(Arc::new)
        .ok_or(RouteError::Cancelled)
    })
}
