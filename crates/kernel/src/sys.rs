// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! What the core asks of the platform: worker threads and a clock.
//!
//! WebAssembly without thread support (`wasm32-unknown-unknown`, as used
//! by the JavaScript package) can neither start a thread nor read the
//! clock through `std`: both panic there. Every use goes through this
//! module, which runs the workers one after another on the calling thread
//! on such targets. Results never depend on the number of workers, so they
//! are the same either way.

/// Whether threads can be started on this target.
const CAN_SPAWN: bool = !cfg!(target_family = "wasm");

/// Cores available to the worker threads: 1 where no thread can be
/// started.
pub(crate) fn cores() -> usize {
    if !CAN_SPAWN {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Use the caller for the first job and at most one extra thread for
/// each remaining job. Join in input order. The scope also joins any
/// outstanding threads if the caller or another worker unwinds.
pub(crate) fn scoped<S: Send, T: Send>(
    states: impl IntoIterator<Item = S>,
    work: impl Fn(S) -> T + Sync,
) -> Vec<T> {
    let mut states = states.into_iter();
    if !CAN_SPAWN || matches!(states.size_hint().1, Some(0 | 1)) {
        return states.map(work).collect();
    }
    let Some(first) = states.next() else {
        return Vec::new();
    };
    let work = &work;
    std::thread::scope(|scope| {
        let handles: Vec<_> = states.map(|s| scope.spawn(move || work(s))).collect();
        let mut results = Vec::with_capacity(handles.len() + 1);
        results.push(work(first));
        results.extend(handles.into_iter().map(|handle| {
            handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        }));
        results
    })
}

/// A seed that differs from call to call, for Monte Carlo draws without a
/// seed: the clock in nanoseconds, as R5 seeds them. Where `std` has no
/// clock (WebAssembly), a counter mixed with a constant, which differs
/// from call to call within a process but repeats from one process to the
/// next; the JavaScript package draws a seed of its own instead.
pub(crate) fn clock_seed() -> i64 {
    if cfg!(target_family = "wasm") {
        use std::sync::atomic::{AtomicU64, Ordering};
        static CALLS: AtomicU64 = AtomicU64::new(0);
        // splitmix64 of the call count
        let mut z = CALLS
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        return (z ^ (z >> 31)) as i64;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::{sync::Barrier, thread};

    #[test]
    fn caller_participates_and_order_does_not_depend_on_completion() {
        let caller = thread::current().id();
        let start = Barrier::new(4);
        let rows = scoped(0..4, |i| {
            start.wait();
            (i, thread::current().id())
        });
        assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(rows.iter().filter(|r| r.1 == caller).count(), 1);
        assert!(scoped(0..0, |_| unreachable!()).is_empty());
        assert_eq!(scoped([1], |_| thread::current().id()), [caller]);
    }

    #[test]
    fn worker_failures_unwind_after_every_sibling_finishes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for fail in 0..4 {
            let finished = AtomicUsize::new(0);
            let result = std::panic::catch_unwind(|| {
                scoped(0..4, |i| {
                    if i == fail {
                        std::panic::panic_any(i);
                    }
                    finished.fetch_add(1, Ordering::Relaxed);
                })
            });
            assert_eq!(result.unwrap_err().downcast_ref::<i32>(), Some(&fail));
            assert_eq!(finished.load(Ordering::Relaxed), 3);
        }
    }
}
