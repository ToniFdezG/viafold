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
/// each remaining job. Join in input order. Jobs must be independent
/// and able to run serially, including when a worker cannot start.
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
    let pending = states.map(Job::new).collect::<Vec<_>>();
    std::thread::scope(|scope| {
        dispatch(first, &pending, &work, |job| {
            std::thread::Builder::new().spawn_scoped(scope, || work(job.take()))
        })
    })
}

/// A failed spawn drops its closure, so keep ownership here until a
/// thread actually begins. Move a state once, before running any code.
struct Job<S>(std::sync::Mutex<Option<S>>);

impl<S> Job<S> {
    fn new(state: S) -> Self {
        Self(std::sync::Mutex::new(Some(state)))
    }

    fn take(&self) -> S {
        self.0
            .lock()
            .expect("state lock poisoned")
            .take()
            .expect("job already claimed")
    }
}

fn dispatch<'a, S, T>(
    first: S,
    pending: &'a [Job<S>],
    work: &impl Fn(S) -> T,
    mut spawn: impl FnMut(&'a Job<S>) -> std::io::Result<std::thread::ScopedJoinHandle<'a, T>>,
) -> Vec<T> {
    let mut handles = Vec::with_capacity(pending.len());
    for job in pending {
        let Ok(worker) = spawn(job) else {
            // Do not retry under thread pressure. Neither this job nor
            // any later job has been claimed.
            break;
        };
        handles.push(worker);
    }
    let remaining = &pending[handles.len()..];
    let mut results = Vec::with_capacity(pending.len() + 1);
    results.push(work(first));
    for handle in handles {
        // A panic after claiming work is a computation failure. Never
        // run that job again. The scope still joins the other siblings.
        results.push(
            handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
        );
    }
    results.extend(remaining.iter().map(|job| work(job.take())));
    results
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
mod tests;
