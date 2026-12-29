//! Queue capacity, cancellation and ordering under a paused clock.
use super::*;

use std::pin::Pin;
use std::task::{Context, Poll, Waker};

#[path = "http_admission_model.rs"]
mod model;

impl Admission {
    fn free_workers(&self) -> usize {
        self.pool.state.lock().unwrap().free_workers
    }

    fn free_places(&self) -> usize {
        self.pool.state.lock().unwrap().free_places
    }

    fn available(&self, group: &Group) -> (usize, usize) {
        let state = self.pool.state.lock().unwrap();
        let queue = &state.groups[&Some(*group)];
        (
            group.workers - queue.active,
            group.max_queued - queue.waiting.len(),
        )
    }

    pub(in crate::http) async fn reserve_all(&self, count: usize) -> Vec<Permit> {
        let mut permits = Vec::new();
        while permits.len() < count {
            match self.try_enter(None) {
                Ok(permit) => permits.push(permit),
                Err(_) => self.pool.released.notified().await,
            }
        }
        permits
    }
}

fn poll<F: Future + ?Sized>(job: Pin<&mut F>) -> Poll<F::Output> {
    job.poll(&mut Context::from_waker(Waker::noop()))
}

#[tokio::test(start_paused = true)]
async fn waiters_run_in_order_and_excess_demand_is_refused_immediately() {
    let gate = Admission::new(
        2,
        Some(Waiting {
            capacity: 2,
            timeout: Duration::from_secs(1),
        }),
    );
    let a = gate.enter(None).await.unwrap();
    let b = gate.enter(None).await.unwrap();
    let mut first = Box::pin(gate.enter(None));
    let mut second = Box::pin(gate.enter(None));
    assert!(poll(first.as_mut()).is_pending());
    assert!(poll(second.as_mut()).is_pending());
    assert!(matches!(
        poll(Box::pin(gate.enter(None)).as_mut()),
        Poll::Ready(None)
    ));
    drop(a);
    assert!(poll(second.as_mut()).is_pending());
    let admitted = first.await.unwrap();
    drop(b);
    assert!(second.await.is_some());
    drop(admitted);
    assert_eq!(gate.free_workers(), 2);
}

#[tokio::test(start_paused = true)]
async fn dropping_a_waiter_or_expiring_the_clock_releases_queue_capacity() {
    let wait = Duration::from_millis(80);
    let gate = Admission::new(
        1,
        Some(Waiting {
            capacity: 1,
            timeout: wait,
        }),
    );
    let active = gate.enter(None).await.unwrap();
    let mut gone = Box::pin(gate.enter(None));
    assert!(poll(gone.as_mut()).is_pending());
    drop(gone);
    let mut late = Box::pin(gate.enter(None));
    assert!(poll(late.as_mut()).is_pending());
    tokio::time::advance(wait - Duration::from_millis(1)).await;
    assert!(poll(late.as_mut()).is_pending());
    tokio::time::advance(Duration::from_millis(1)).await;
    assert!(late.await.is_none());
    let mut next = Box::pin(gate.enter(None));
    assert!(poll(next.as_mut()).is_pending());
    drop(active);
    assert!(next.await.is_some());
    assert_eq!(gate.free_workers(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_queue_can_be_wider_or_narrower_than_the_active_pool() {
    for (workers, capacity) in [(8, 24), (8, 1), (1, 7)] {
        let gate = Admission::new(
            workers,
            Some(Waiting {
                capacity,
                timeout: Duration::from_secs(1),
            }),
        );
        let mut running = Vec::new();
        for _ in 0..workers {
            running.push(gate.enter(None).await.unwrap());
        }
        let mut waiting = Vec::new();
        for _ in 0..capacity {
            let mut request = Box::pin(gate.enter(None));
            assert!(poll(request.as_mut()).is_pending());
            waiting.push(request);
        }
        assert!(matches!(
            poll(Box::pin(gate.enter(None)).as_mut()),
            Poll::Ready(None)
        ));
        // A cancelled caller should release only one place. A later
        // request must still wait behind every remaining caller.
        drop(waiting.remove(capacity / 2));
        let mut replacement = Box::pin(gate.enter(None));
        assert!(poll(replacement.as_mut()).is_pending());
        assert!(matches!(
            poll(Box::pin(gate.enter(None)).as_mut()),
            Poll::Ready(None)
        ));
        drop(running.pop().unwrap());
        for request in waiting {
            assert!(poll(replacement.as_mut()).is_pending());
            drop(request.await.unwrap());
        }
        drop(replacement.await.unwrap());
        assert_eq!(gate.free_workers(), 1);
        drop(running);
        assert_eq!(gate.free_workers(), workers);
    }
}

#[tokio::test(start_paused = true)]
async fn a_free_worker_cannot_revive_an_expired_waiter() {
    let wait = Duration::from_millis(80);
    for (elapsed, expected) in [(79, true), (80, false), (81, false)] {
        let gate = Admission::new(
            1,
            Some(Waiting {
                capacity: 2,
                timeout: wait,
            }),
        );
        let active = gate.enter(None).await.unwrap();
        let mut first = Box::pin(gate.enter(None));
        assert!(poll(first.as_mut()).is_pending());
        tokio::time::advance(Duration::from_millis(40)).await;
        let mut next = Box::pin(gate.enter(None));
        assert!(poll(next.as_mut()).is_pending());
        // The runtime has not polled the first waiter again. Both
        // its timer and a worker can be ready on the next poll.
        tokio::time::advance(Duration::from_millis(elapsed - 40)).await;
        drop(active);
        let result = first.await;
        assert_eq!(result.is_some(), expected, "waited {elapsed} ms");
        drop(result);
        let worker = next.await.unwrap();
        assert_eq!(gate.free_workers(), 0);
        assert_eq!(gate.free_places(), 2);
        drop(worker);
        assert_eq!(gate.free_workers(), 1);
    }
}

fn queued(workers: usize, capacity: usize) -> Admission {
    Admission::new(
        workers,
        Some(Waiting {
            capacity,
            timeout: Duration::from_millis(80),
        }),
    )
}

#[tokio::test(start_paused = true)]
async fn graph_waiters_leave_workers_and_queue_slots_for_other_ids() {
    let gate = queued(2, 2);
    let one = Group::new(0, 1, 1);
    let two = Group::new(1, 1, 2);
    let a = gate.enter(Some(&one)).await.unwrap();
    let mut first = Box::pin(gate.enter(Some(&one)));
    assert!(poll(first.as_mut()).is_pending());
    assert!(gate.enter(Some(&one)).await.is_none());
    assert_eq!(gate.free_workers(), 1);
    let b = gate.enter(Some(&two)).await.unwrap();
    let mut second = Box::pin(gate.enter(Some(&two)));
    assert!(poll(second.as_mut()).is_pending());
    // The server-wide queue is full, even with one local place left.
    assert!(gate.enter(Some(&two)).await.is_none());
    assert!(gate.enter(None).await.is_none());
    drop(b);
    let next_b = second.await.unwrap();
    assert!(poll(first.as_mut()).is_pending());
    drop(a);
    let next_a = first.await.unwrap();
    assert_eq!(gate.free_workers(), 0);
    drop((next_a, next_b));
    assert_eq!(gate.free_workers(), 2);
    assert_eq!(gate.free_places(), 2);
    assert_eq!(gate.available(&one).1, 1);
    assert_eq!(gate.available(&two).1, 2);
}

#[tokio::test(start_paused = true)]
async fn waiting_for_a_graph_and_a_worker_consumes_one_deadline() {
    for (elapsed, expected) in [(79, true), (80, false), (81, false)] {
        let gate = queued(1, 2);
        let graph = Group::new(0, 1, 1);
        let running = gate.enter(Some(&graph)).await.unwrap();
        let mut other = Box::pin(gate.enter(None));
        let mut request = Box::pin(gate.enter(Some(&graph)));
        assert!(poll(other.as_mut()).is_pending());
        assert!(poll(request.as_mut()).is_pending());
        tokio::time::advance(Duration::from_millis(40)).await;
        drop(running);
        let other = other.await.unwrap();
        assert!(poll(request.as_mut()).is_pending());
        // Waiting for a worker holds a queue place, never an active slot.
        assert_eq!(gate.available(&graph).0, 1);
        assert_eq!(gate.available(&graph).1, 0);
        tokio::time::advance(Duration::from_millis(elapsed - 40)).await;
        drop(other);
        assert_eq!(request.await.is_some(), expected, "waited {elapsed} ms");
        assert_eq!(gate.available(&graph).0, 1);
        assert_eq!(gate.available(&graph).1, 1);
        assert_eq!(gate.free_workers(), 1);
        assert_eq!(gate.free_places(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_before_and_after_promotion_returns_every_reservation() {
    let gate = queued(1, 2);
    let graph = Group::new(0, 1, 2);
    for _ in 0..32 {
        let running = gate.enter(None).await.unwrap();
        let mut global = Box::pin(gate.enter(Some(&graph)));
        let mut local = Box::pin(gate.enter(Some(&graph)));
        assert!(poll(global.as_mut()).is_pending());
        assert!(poll(local.as_mut()).is_pending());
        assert_eq!(gate.available(&graph).1, 0);
        drop(local);
        drop(running);
        // The worker has been assigned but the task has not resumed.
        drop(global);
        assert_eq!(gate.available(&graph).0, 1);
        assert_eq!(gate.available(&graph).1, 2);
        assert_eq!(gate.free_workers(), 1);
        assert_eq!(gate.free_places(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn zero_queue_refuses_at_either_limit_without_reserving_a_slot() {
    let gate = queued(2, 2);
    let graph = Group::new(0, 1, 0);
    let running = gate.enter(Some(&graph)).await.unwrap();
    let mut local = Box::pin(gate.enter(Some(&graph)));
    assert!(matches!(poll(local.as_mut()), Poll::Ready(None)));
    drop(running);

    let all = gate.reserve_all(2).await;
    let mut shared = Box::pin(gate.enter(Some(&graph)));
    assert!(matches!(poll(shared.as_mut()), Poll::Ready(None)));
    assert_eq!(gate.available(&graph).0, 1);
    assert_eq!(gate.free_places(), 2);
    drop(all);
    assert!(gate.enter(Some(&graph)).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn reassignment_frees_the_waiting_place_before_the_next_poll() {
    for scoped in [false, true] {
        let gate = queued(1, 1);
        let group = scoped.then(|| Group::new(0, 1, 1));
        let running = gate.enter(group.as_ref()).await.unwrap();
        let mut first = Box::pin(gate.enter(group.as_ref()));
        assert!(poll(first.as_mut()).is_pending());
        drop(running);

        // A client can send its next request when the old response ends.
        // The worker has been assigned to the first caller, but that
        // caller has not yet been polled by the runtime.
        let mut next = Box::pin(gate.enter(group.as_ref()));
        assert!(poll(next.as_mut()).is_pending(), "scoped: {scoped}");
        let mut excess = Box::pin(gate.enter(group.as_ref()));
        assert!(matches!(poll(excess.as_mut()), Poll::Ready(None)));
        let promoted = first.await.unwrap();
        assert!(poll(next.as_mut()).is_pending());
        drop(promoted);
        assert!(next.await.is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn promotion_counts_only_waiters_eligible_for_the_released_worker() {
    let gate = queued(2, 1);
    let limited = Group::new(0, 1, 1);
    let a = gate.enter(Some(&limited)).await.unwrap();
    let b = gate.enter(None).await.unwrap();
    let mut waiting = Box::pin(gate.enter(Some(&limited)));
    assert!(poll(waiting.as_mut()).is_pending());
    drop(b);

    // One free server worker cannot admit a second caller on this ID.
    let mut excess = Box::pin(gate.enter(Some(&limited)));
    assert!(matches!(poll(excess.as_mut()), Poll::Ready(None)));
    let other = gate.enter(None).await.unwrap();
    drop(a);
    let mut next = Box::pin(gate.enter(None));
    assert!(poll(next.as_mut()).is_pending());
    drop(waiting);
    let replacement = next.await.unwrap();
    drop((other, replacement));
    assert!(gate.enter(Some(&limited)).await.is_some());
}
