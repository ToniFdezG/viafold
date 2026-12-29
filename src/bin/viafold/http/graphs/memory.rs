//! Byte reservations live as long as their owners. Only the directory can
//! spend credits. Closing the last reader can return them on any thread.
use super::{Failure, Key, Layers, Revision, Slot};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Memory {
    free: Arc<AtomicU64>,
}

/// Keep this field last in its owner so the allocation drops first.
pub(in crate::http) struct Charge {
    free: Arc<AtomicU64>,
    bytes: u64,
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.free.fetch_add(self.bytes, Ordering::Release);
    }
}

impl Charge {
    pub(super) fn split(&mut self, n: u64) -> Self {
        self.bytes -= n;
        Self {
            free: self.free.clone(),
            bytes: n,
        }
    }

    pub(super) fn retain(&mut self, n: u64) {
        let released = self.bytes - n;
        self.bytes = n;
        self.free.fetch_add(released, Ordering::Release);
    }

    fn absorb(&mut self, mut other: Self) {
        debug_assert!(Arc::ptr_eq(&self.free, &other.free));
        self.bytes += other.bytes;
        other.bytes = 0;
    }
}

impl Memory {
    pub(super) fn new(bytes: u64) -> Self {
        Self {
            free: Arc::new(AtomicU64::new(bytes)),
        }
    }

    pub(super) fn available(&self) -> u64 {
        self.free.load(Ordering::Acquire)
    }

    /// The caller holds the directory lock. No other thread can charge
    /// memory or acquire a new reference to an idle entry during selection.
    pub(super) fn reserve(
        &mut self,
        slots: &mut [Slot],
        protect: Key,
        bytes: u64,
        retired: &mut Vec<Layers>,
    ) -> Result<Charge, Failure> {
        let available = self.available();
        if bytes <= available {
            return Ok(self.take(bytes));
        }

        // Prove the request fits before disturbing any warm graph.
        let mut idle: Vec<_> = slots
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| {
                let current = slot.current.as_ref()?;
                (Key(i) != protect && Arc::strong_count(current) == 1).then_some((
                    slot.touched,
                    i,
                    current.charge.bytes,
                ))
            })
            .collect();
        idle.sort_unstable();
        let needed = bytes - available;
        let mut reclaimed = 0;
        let last = idle
            .iter()
            .position(|(_, _, size)| {
                reclaimed += size;
                reclaimed >= needed
            })
            .ok_or(Failure::Capacity)?;

        // Charge only the part not covered by the retiring graphs.
        // Their full reservations stay held until destruction outside
        // the lock. Other callers can still use uncommitted free bytes.
        let mut grant = self.take(bytes.saturating_sub(reclaimed));
        for &(_, i, _) in &idle[..=last] {
            let idle = slots[i].current.take().expect("selected an idle graph");
            let Revision { layers, charge } =
                Arc::into_inner(idle).expect("idle graph is exclusive");
            retired.push(layers);
            grant.absorb(charge);
        }
        Ok(grant)
    }

    fn take(&mut self, bytes: u64) -> Charge {
        self.free.fetch_sub(bytes, Ordering::Relaxed);
        Charge {
            free: self.free.clone(),
            bytes,
        }
    }
}
