//! Queue capacity, cancellation and ordering under a paused clock.
use super::*;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use tokio::runtime::Builder;

fn poll<F: Future>(job: Pin<&mut F>) -> Poll<F::Output> {
    job.poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn waiters_run_in_order_and_excess_demand_is_refused_immediately() {
    Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let gate = Admission::new(
                2,
                Some(Waiting {
                    capacity: 2,
                    timeout: Duration::from_secs(1),
                }),
            );
            let a = gate.enter().await.unwrap();
            let b = gate.enter().await.unwrap();
            let mut first = Box::pin(gate.enter());
            let mut second = Box::pin(gate.enter());
            assert!(poll(first.as_mut()).is_pending());
            assert!(poll(second.as_mut()).is_pending());
            assert!(matches!(
                poll(Box::pin(gate.enter()).as_mut()),
                Poll::Ready(None)
            ));
            drop(a);
            assert!(poll(second.as_mut()).is_pending());
            let admitted = first.await.unwrap();
            drop(b);
            assert!(second.await.is_some());
            drop(admitted);
            assert_eq!(gate.active.available_permits(), 2);
        });
}

#[test]
fn dropping_a_waiter_or_expiring_the_clock_releases_queue_capacity() {
    Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let wait = Duration::from_millis(80);
            let gate = Admission::new(
                1,
                Some(Waiting {
                    capacity: 1,
                    timeout: wait,
                }),
            );
            let active = gate.enter().await.unwrap();
            let mut gone = Box::pin(gate.enter());
            assert!(poll(gone.as_mut()).is_pending());
            drop(gone);
            let mut late = Box::pin(gate.enter());
            assert!(poll(late.as_mut()).is_pending());
            tokio::time::advance(wait - Duration::from_millis(1)).await;
            assert!(poll(late.as_mut()).is_pending());
            tokio::time::advance(Duration::from_millis(1)).await;
            assert!(late.await.is_none());
            let mut next = Box::pin(gate.enter());
            assert!(poll(next.as_mut()).is_pending());
            drop(active);
            assert!(next.await.is_some());
            assert_eq!(gate.active.available_permits(), 1);
        });
}

#[test]
fn the_queue_can_be_wider_or_narrower_than_the_active_pool() {
    Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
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
                    running.push(gate.enter().await.unwrap());
                }
                let mut waiting = Vec::new();
                for _ in 0..capacity {
                    let mut request = Box::pin(gate.enter());
                    assert!(poll(request.as_mut()).is_pending());
                    waiting.push(request);
                }
                assert!(matches!(
                    poll(Box::pin(gate.enter()).as_mut()),
                    Poll::Ready(None)
                ));
                // A cancelled caller should release only one place. A later
                // request must still wait behind every remaining caller.
                drop(waiting.remove(capacity / 2));
                let mut replacement = Box::pin(gate.enter());
                assert!(poll(replacement.as_mut()).is_pending());
                assert!(matches!(
                    poll(Box::pin(gate.enter()).as_mut()),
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
        });
}
