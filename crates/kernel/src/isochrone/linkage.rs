// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! The links of a grid's cells to the streets, kept with the network for
//! later surfaces (R5 `LinkageCache` of `LinkedPointSet`s).
//!
//! Linking every cell of a Web Mercator grid is most of the work of a
//! travel-time surface from a few origins (some 160,000 cells for Porto
//! Alegre at zoom 12). A cell's link ([`find_split`](crate::street::link::find_split))
//! depends on the network's edges, the cell's centre and the mode's link
//! flag, and on nothing else: not on speeds, limits or any other routing
//! parameter. R5 keys its linkages the same way (point set, street layer,
//! street mode; the link radii are constants). A grid is fixed by the
//! network's envelope and the zoom, so the key here is the grid itself
//! with the mode. The network's arrays do not change once it can be routed
//! on (see the invariant on [`StreetNetwork`]'s fields), so a kept linkage
//! is never stale; `TransitLayer::link_stops` drops them all the same.

use super::grid::WebMercatorGrid;
use crate::street::link::{link_points, Split};
use crate::street::{Mode, StreetNetwork};
use crate::{CancelToken, RouteError};
use std::sync::{Arc, Mutex, MutexGuard};

/// The links of every cell of a grid, in cell order (`None` for a cell
/// that cannot be linked).
pub(crate) type Links = Arc<Vec<Option<Split>>>;

/// Most linkages kept (R5's `LINKAGE_CACHE_SIZE`).
const MAX_ENTRIES: usize = 9;

/// Hard cap on retained cell linkages. Larger arrays live only for the active query.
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

/// The linkages a [`StreetNetwork`] keeps, most recently used first, at
/// most [`MAX_ENTRIES`] and [`MAX_BYTES`]. Clones share the linkages,
/// which never change once built.
#[derive(Default)]
pub(crate) struct Cache(Mutex<Vec<(Key, Links)>>);

impl Cache {
    fn lock(&self) -> MutexGuard<'_, Vec<(Key, Links)>> {
        // nothing panics while holding the lock, but a poisoned list is
        // still a valid one
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The linkage kept for `key`, marked the most recently used.
    fn get(&self, key: Key) -> Option<Links> {
        let mut k = self.lock();
        let i = k.iter().position(|e| e.0 == key)?;
        let e = k.remove(i);
        let links = Arc::clone(&e.1);
        k.insert(0, e);
        Some(links)
    }

    /// Keep `links` for `key` as the most recently used, dropping the
    /// least recently used linkages beyond the bounds.
    fn put(&self, key: Key, links: Links) {
        if bytes_of(links.len()) > MAX_BYTES {
            return;
        }
        let mut k = self.lock();
        k.retain(|e| e.0 != key);
        k.insert(0, (key, links));
        let mut total = 0;
        let mut kept = 0;
        k.retain(|e| {
            total += bytes_of(e.1.len());
            kept += 1;
            kept <= MAX_ENTRIES && total <= MAX_BYTES
        });
    }
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        Cache(Mutex::new(self.lock().clone()))
    }
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let k = self.lock();
        let mut l = f.debug_list();
        for (key, links) in k.iter() {
            l.entry(&format_args!(
                "{:?} at zoom {}: {} cells, {} bytes",
                key.mode,
                key.grid.zoom(),
                links.len(),
                bytes_of(links.len())
            ));
        }
        l.finish()
    }
}

/// The links of `grid`'s cells by `mode`: the network's kept ones, or else
/// linked now on up to `n_threads` threads and kept.
/// [`RouteError::Cancelled`] when `cancel` is cancelled while linking.
pub(crate) fn grid_links(
    net: &StreetNetwork,
    grid: &WebMercatorGrid,
    mode: Mode,
    n_threads: usize,
    cancel: &CancelToken,
) -> Result<Links, RouteError> {
    let key = Key { grid: *grid, mode };
    if let Some(links) = net.grid_links.get(key) {
        return Ok(links);
    }
    let links = link_points(
        net,
        grid.n_cells(),
        |i| grid.cell_center(i),
        mode,
        n_threads,
        cancel,
    )
    .ok_or(RouteError::Cancelled)?;
    let links = Arc::new(links);
    net.grid_links.put(key, Arc::clone(&links));
    Ok(links)
}
