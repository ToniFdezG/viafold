//! Queue capacity, cancellation and ordering under a paused clock.
use super::*;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

fn poll<F: Future>(job: Pin<&mut F>) -> Poll<F::Output> {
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
    assert_eq!(gate.active.available_permits(), 2);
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
    assert_eq!(gate.active.available_permits(), 1);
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
        assert_eq!(gate.active.available_permits(), 1);
        drop(running);
        assert_eq!(gate.active.available_permits(), workers);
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
        assert_eq!(gate.active.available_permits(), 0);
        assert_eq!(gate.queue.as_ref().unwrap().pending.available_permits(), 2);
        drop(worker);
        assert_eq!(gate.active.available_permits(), 1);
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
    let one = Group::new(1, 1);
    let two = Group::new(1, 2);
    let a = gate.enter(Some(&one)).await.unwrap();
    let mut first = Box::pin(gate.enter(Some(&one)));
    assert!(poll(first.as_mut()).is_pending());
    assert!(gate.enter(Some(&one)).await.is_none());
    assert_eq!(gate.active.available_permits(), 1);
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
    assert_eq!(gate.active.available_permits(), 0);
    drop((next_a, next_b));
    assert_eq!(gate.active.available_permits(), 2);
    assert_eq!(gate.queue.unwrap().pending.available_permits(), 2);
    assert_eq!(one.pending.available_permits(), 1);
    assert_eq!(two.pending.available_permits(), 2);
}

#[tokio::test(start_paused = true)]
async fn waiting_for_a_graph_and_a_worker_consumes_one_deadline() {
    for (elapsed, expected) in [(79, true), (80, false), (81, false)] {
        let gate = queued(1, 2);
        let graph = Group::new(1, 1);
        let running = gate.enter(Some(&graph)).await.unwrap();
        let mut other = Box::pin(gate.enter(None));
        let mut request = Box::pin(gate.enter(Some(&graph)));
        assert!(poll(other.as_mut()).is_pending());
        assert!(poll(request.as_mut()).is_pending());
        tokio::time::advance(Duration::from_millis(40)).await;
        drop(running);
        let other = other.await.unwrap();
        assert!(poll(request.as_mut()).is_pending());
        assert_eq!(graph.active.available_permits(), 0);
        assert_eq!(graph.pending.available_permits(), 0);
        tokio::time::advance(Duration::from_millis(elapsed - 40)).await;
        drop(other);
        assert_eq!(request.await.is_some(), expected, "waited {elapsed} ms");
        assert_eq!(graph.active.available_permits(), 1);
        assert_eq!(graph.pending.available_permits(), 1);
        assert_eq!(gate.active.available_permits(), 1);
        assert_eq!(gate.queue.unwrap().pending.available_permits(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_at_either_gate_returns_every_reservation() {
    let gate = queued(1, 2);
    let graph = Group::new(1, 2);
    for _ in 0..32 {
        let running = gate.enter(None).await.unwrap();
        let mut global = Box::pin(gate.enter(Some(&graph)));
        let mut local = Box::pin(gate.enter(Some(&graph)));
        assert!(poll(global.as_mut()).is_pending());
        assert!(poll(local.as_mut()).is_pending());
        assert_eq!(graph.pending.available_permits(), 0);
        drop(local);
        drop(running);
        // The worker has been assigned but the task has not resumed.
        drop(global);
        assert_eq!(graph.active.available_permits(), 1);
        assert_eq!(graph.pending.available_permits(), 2);
        assert_eq!(gate.active.available_permits(), 1);
        assert_eq!(gate.queue.as_ref().unwrap().pending.available_permits(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn zero_queue_refuses_at_either_limit_without_reserving_a_slot() {
    let gate = queued(2, 2);
    let graph = Group::new(1, 0);
    let running = gate.enter(Some(&graph)).await.unwrap();
    let mut local = Box::pin(gate.enter(Some(&graph)));
    assert!(matches!(poll(local.as_mut()), Poll::Ready(None)));
    drop(running);

    let all = gate.reserve_all(2).await.unwrap();
    let mut shared = Box::pin(gate.enter(Some(&graph)));
    assert!(matches!(poll(shared.as_mut()), Poll::Ready(None)));
    assert_eq!(graph.active.available_permits(), 1);
    assert_eq!(gate.queue.as_ref().unwrap().pending.available_permits(), 2);
    drop(all);
    assert!(gate.enter(Some(&graph)).await.is_some());
}
