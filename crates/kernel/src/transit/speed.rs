//! Speed-specific station transfers. A request borrows the compiled
//! distances and materializes only the affected rows it actually visits.
use super::{
    station::Rate,
    walk::{TransferBuilder, TransferRows},
    TransitLayer,
};
use crate::{shared::Shared, CancelToken, StreetNetwork};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;

mod lower;

type Row = [(u32, i32)];

/// Only the immutable reference table is serialized. A derived view
/// holds its own token. Neither the cache nor its entries retain a token.
#[derive(Clone)]
pub(crate) struct Transfers {
    pub(super) base: Shared<TransferRows>,
    view: Option<Arc<View>>,
}
impl std::fmt::Debug for Transfers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transfers")
            .field("stops", &self.base.len())
            .field(
                "speed_mms",
                &self.view.as_ref().map_or(1000, |v| v.rows.speed.mms),
            )
            .finish()
    }
}

impl From<TransferRows> for Transfers {
    fn from(base: TransferRows) -> Self {
        Self {
            base: base.into(),
            view: None,
        }
    }
}

impl Transfers {
    /// None means cancellation while preparing a cold row. An empty
    /// slice is a complete search that found no outgoing transfers.
    #[inline]
    pub(crate) fn row(&self, stop: usize) -> Option<&Row> {
        if let Some(view) = &self.view {
            if let Some(slot) = view.rows.slot(stop) {
                return view.get(stop, slot);
            }
        }
        Some(&self.base[stop])
    }

    /// The lower-bound graph is reusable only for the same transfer costs.
    pub(crate) fn rate(&self) -> Option<Rate> {
        self.view.as_ref().map(|view| view.rows.speed)
    }

    /// Recheck a transfer affected by fractional station pricing even
    /// when neither endpoint is itself a mapped platform.
    pub(crate) fn fractional_from(&self, stop: u32) -> bool {
        self.view.as_ref().is_some_and(|view| {
            view.rows.speed.fractional() && view.rows.slot(stop as usize).is_some()
        })
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.cancel.is_cancelled())
    }
}

/// One resident speed per graph in addition to the base. An active
/// view pins its speed across replacement. The graph only keeps a
/// weak reference to the search buffers used for cold rows.
#[derive(Debug)]
pub(super) struct SpeedCache {
    positions: OnceLock<Arc<Positions>>,
    lower: OnceLock<lower::Lower>,
    state: Mutex<State>,
    vertices: Shared<Vec<i32>>,
    patterns: Shared<Vec<Vec<u32>>>,
    count: usize,
}

#[derive(Debug, Default)]
struct State {
    current: Option<Arc<Rows>>,
    pending: Weak<Rows>,
    work: Weak<Workspace>,
}

#[derive(Debug)]
struct Rows {
    speed: Rate,
    positions: Arc<Positions>,
    ready: Vec<OnceLock<Box<Row>>>,
}

/// The marked origins are identical at every alternate speed. Each
/// block stores its first slot and a mask for the next 32 stop indices.
/// The graph limits the number of stops to i32::MAX.
#[derive(Debug)]
struct Positions {
    blocks: Box<[(u32, u32)]>,
    count: usize,
}

impl Positions {
    fn new(timed: &[bool]) -> Self {
        let mut count = 0;
        let blocks = timed
            .chunks(32)
            .map(|chunk| {
                let first = count;
                let mut mask = 0u32;
                for (i, &marked) in chunk.iter().enumerate() {
                    if marked {
                        mask |= 1 << i;
                    }
                }
                count += mask.count_ones();
                (first, mask)
            })
            .collect();
        Self {
            blocks,
            count: count as usize,
        }
    }

    #[inline]
    fn get(&self, stop: usize) -> Option<usize> {
        let &(first, mask) = self.blocks.get(stop / 32)?;
        let bit = 1u32 << (stop % 32);
        (mask & bit != 0).then(|| (first + (mask & (bit - 1)).count_ones()) as usize)
    }
}

impl Rows {
    fn new(speed: Rate, positions: Arc<Positions>) -> Self {
        Self {
            speed,
            ready: (0..positions.count).map(|_| OnceLock::new()).collect(),
            positions,
        }
    }

    fn slot(&self, stop: usize) -> Option<&OnceLock<Box<Row>>> {
        self.ready.get(self.positions.get(stop)?)
    }
}

impl SpeedCache {
    // These are the stop memberships of the reference graph. A date
    // window or a prediction can add a copy of an existing pattern.
    // The copy has the same stops. Keep scratch dimensions and transfer
    // selection tied to the original graph even across such views.
    pub(super) fn new(layer: &TransitLayer) -> Self {
        Self {
            vertices: layer.stop_vertex.clone(),
            patterns: layer.patterns_for_stop.clone(),
            count: layer.patterns.len(),
            positions: OnceLock::new(),
            lower: OnceLock::new(),
            state: Mutex::default(),
        }
    }
    pub(super) fn view(
        self: &Arc<Self>,
        base: &Transfers,
        net: &Arc<StreetNetwork>,
        timed: &[bool],
        speed: Rate,
        cancel: &CancelToken,
    ) -> Transfers {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let work = state.work.upgrade().unwrap_or_else(|| {
            let work = Arc::new(Workspace::default());
            state.work = Arc::downgrade(&work);
            work
        });
        let rows = if let Some(current) = state.current.as_ref().filter(|r| r.speed == speed) {
            current.clone()
        } else if let Some(pending) = state.pending.upgrade().filter(|r| r.speed == speed) {
            pending
        } else {
            let positions = self
                .positions
                .get_or_init(|| Arc::new(Positions::new(timed)));
            let rows = Arc::new(Rows::new(speed, positions.clone()));
            state.pending = Arc::downgrade(&rows);
            rows
        };
        drop(state);
        Transfers {
            base: base.base.clone(),
            view: Some(Arc::new(View {
                net: net.clone(),
                cache: self.clone(),
                work,
                rows,
                cancel: cancel.clone(),
            })),
        }
    }

    /// Keep a ready speed until another request actually builds a row.
    /// An old reader finishing later cannot evict a newer speed.
    fn publish(&self, rows: &Arc<Rows>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.pending.as_ptr() == Arc::as_ptr(rows) {
            state.pending = Weak::new();
            let old = state.current.replace(rows.clone());
            drop(state);
            drop(old);
        }
    }
}

struct View {
    net: Arc<StreetNetwork>,
    cache: Arc<SpeedCache>,
    work: Arc<Workspace>,
    rows: Arc<Rows>,
    cancel: CancelToken,
}

impl View {
    fn builder<'a>(&self, lease: &'a mut Lease<'_>) -> &'a mut TransferBuilder<super::walk::Pages> {
        lease.builder.get_or_insert_with(|| {
            TransferBuilder::new(&self.net, &self.cache.vertices, self.cache.count)
        })
    }

    fn get<'a>(&self, stop: usize, slot: &'a OnceLock<Box<Row>>) -> Option<&'a Row> {
        if let Some(row) = slot.get() {
            return Some(row);
        }
        self.compute(stop, slot)
    }

    #[cold]
    fn compute<'a>(&self, stop: usize, slot: &'a OnceLock<Box<Row>>) -> Option<&'a Row> {
        let mut guard = self.work.acquire(&self.cancel, slot)?;
        if let Some(row) = slot.get() {
            return Some(row);
        }
        let vertex = self.cache.vertices[stop];
        let row = if vertex < 0 {
            Vec::new()
        } else {
            self.builder(&mut guard)
                .row(
                    &self.net,
                    &self.cache.patterns,
                    stop,
                    vertex as u32,
                    self.rows.speed,
                    true,
                )
                .0
        };
        if self.cancel.is_cancelled() {
            return None;
        }
        let result = slot.get_or_init(|| row.into_boxed_slice());
        self.cache.publish(&self.rows);
        Some(result)
    }
}

/// At most one graph-sized search workspace among active views.
/// A cancelled waiter leaves the owner and any completed rows alone.
#[derive(Default)]
struct Workspace {
    state: Mutex<Pool>,
    available: Condvar,
}
#[derive(Default)]
struct Pool {
    busy: bool,
    builder: Option<TransferBuilder<super::walk::Pages>>,
}

struct Lease<'a> {
    workspace: &'a Workspace,
    builder: Option<TransferBuilder<super::walk::Pages>>,
    owned: bool,
}
impl Workspace {
    fn acquire<T>(&self, cancel: &CancelToken, slot: &OnceLock<T>) -> Option<Lease<'_>> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if cancel.is_cancelled() {
                return None;
            }
            if slot.get().is_some() {
                return Some(Lease {
                    workspace: self,
                    builder: None,
                    owned: false,
                });
            }
            if !state.busy {
                state.busy = true;
                return Some(Lease {
                    workspace: self,
                    builder: state.builder.take(),
                    owned: true,
                });
            }
            (state, _) = self
                .available
                .wait_timeout(state, Duration::from_millis(5))
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        let mut state = self
            .workspace
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !std::thread::panicking() {
            state.builder = self.builder.take();
        }
        state.busy = false;
        drop(state);
        self.workspace.available.notify_all()
    }
}
#[cfg(test)]
mod tests;
