// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
use super::{dispatch, scoped, Job};
use std::cell::Cell;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Let a prefix start real threads, then make every later attempt fail.
fn limited<S: Send, T: Send>(
    first: S,
    states: impl IntoIterator<Item = S>,
    limit: usize,
    failure: ErrorKind,
    work: impl Fn(S) -> T + Sync,
) -> Vec<T> {
    let pending = states.into_iter().map(Job::new).collect::<Vec<_>>();
    let mut attempts = 0;
    let results = thread::scope(|scope| {
        dispatch(first, &pending, &work, |job| {
            attempts += 1;
            if attempts > limit {
                return Err(failure.into());
            }
            thread::Builder::new().spawn_scoped(scope, || work(job.take()))
        })
    });
    assert_eq!(attempts, (limit + 1).min(pending.len()));
    results
}

#[test]
fn denied_workers_keep_each_borrowed_state_and_stop_spawning() {
    let caller = thread::current().id();
    for limit in 0..=4 {
        let mut rows = [0; 5];
        let (first, rest) = rows.split_first_mut().unwrap();
        let workers = limited(first, rest, limit, ErrorKind::WouldBlock, |slot| {
            *slot += 1;
            thread::current().id()
        });
        assert_eq!(workers.len(), 5);
        for (i, worker) in workers.iter().enumerate() {
            assert_eq!(*worker == caller, i == 0 || i > limit);
        }
        assert_eq!(rows, [1; 5]);
    }
}

#[test]
fn caller_preserves_errors_and_results_from_unstarted_jobs() {
    // Cell can move to another thread but cannot be shared by reference.
    let result = limited(
        Cell::new(0),
        (1..=4).map(Cell::new),
        1,
        ErrorKind::PermissionDenied,
        |state| match state.into_inner() {
            2 => Err(2),
            i => Ok(i * 2),
        },
    );
    assert_eq!(result, [Ok(0), Ok(2), Err(2), Ok(6), Ok(8)]);
}

#[test]
fn a_failed_worker_is_never_replayed_after_a_spawn_error() {
    let visits = [const { AtomicUsize::new(0) }; 5];
    let failure = std::panic::catch_unwind(|| {
        limited(0, 1..5, 2, ErrorKind::WouldBlock, |i: usize| {
            visits[i].fetch_add(1, Ordering::Relaxed);
            if i == 1 {
                std::panic::panic_any(i);
            }
        })
    });
    assert_eq!(failure.unwrap_err().downcast_ref::<usize>(), Some(&1));
    assert_eq!(visits.map(AtomicUsize::into_inner), [1, 1, 1, 0, 0]);
}

#[test]
fn caller_participates_and_order_does_not_depend_on_completion() {
    let caller = thread::current().id();
    let rows = scoped(0..4, |i| (i, thread::current().id()));
    assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert_eq!(rows[0].1, caller);
    assert!(scoped(0..0, |_| unreachable!()).is_empty());
    assert_eq!(scoped([1], |_| thread::current().id()), [caller]);
}

#[test]
fn worker_failures_unwind_after_every_started_sibling_finishes() {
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
