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
            let gate = Admission::new(2, Some(Duration::from_secs(1)));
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
            let gate = Admission::new(1, Some(wait));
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
