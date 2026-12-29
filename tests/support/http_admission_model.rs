//! Compare the indexed queues with a linear scan in arrival order.
//! A paused clock leaves cancellation and worker assignment as the only
//! events that can change the set of running calls.
use super::*;

struct Call<'a> {
    key: Key,
    request: Pin<Box<dyn Future<Output = Option<Permit>> + 'a>>,
    running: Option<Permit>,
}

fn has_room(calls: &[Call<'_>], key: Key, workers: usize) -> bool {
    let running = || calls.iter().filter(|call| call.running.is_some());
    running().count() < workers
        && key.is_none_or(|group| running().filter(|call| call.key == key).count() < group.workers)
}

fn can_wait(calls: &[Call<'_>], key: Key, places: usize) -> bool {
    let pending = || calls.iter().filter(|call| call.running.is_none());
    pending().count() < places
        && key
            .is_none_or(|group| pending().filter(|call| call.key == key).count() < group.max_queued)
}

fn check_next(calls: &mut [Call<'_>], workers: usize) {
    let next = calls
        .iter()
        .position(|call| call.running.is_none() && has_room(calls, call.key, workers));
    // Poll in reverse order to expose any dependence on wake order.
    for (index, call) in calls.iter_mut().enumerate().rev() {
        if call.running.is_none() {
            let result = poll(call.request.as_mut());
            assert_eq!(result.is_ready(), Some(index) == next);
            if let Poll::Ready(value) = result {
                call.running = Some(value.expect("the first eligible request must start"));
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn indexed_queues_match_a_linear_scan_across_arrivals_and_cancellations() {
    let groups = [
        None,
        Some(Group::new(0, 1, 3)),
        Some(Group::new(1, 1, 3)),
        Some(Group::new(2, 1, 0)),
        Some(Group::new(3, 2, 5)),
    ];
    let mut seed = 43_u32;
    let mut choose = |count: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % count
    };
    for (workers, places) in [(2, 0), (2, 1), (2, 4), (3, 12), (8, 24)] {
        let gate = queued(workers, places);
        let mut calls = Vec::new();
        for _ in 0..10_000 {
            if calls.is_empty() || choose(5) < 3 {
                let key = &groups[choose(groups.len())];
                let mut request = Box::pin(gate.enter(key.as_ref()));
                let running = match poll(request.as_mut()) {
                    Poll::Ready(Some(permit)) => {
                        assert!(has_room(&calls, *key, workers));
                        Some(permit)
                    }
                    Poll::Ready(None) => {
                        assert!(!has_room(&calls, *key, workers));
                        assert!(!can_wait(&calls, *key, places));
                        continue;
                    }
                    Poll::Pending => {
                        assert!(!has_room(&calls, *key, workers));
                        assert!(can_wait(&calls, *key, places));
                        None
                    }
                };
                calls.push(Call {
                    key: *key,
                    request,
                    running,
                });
            } else {
                calls.remove(choose(calls.len()));
                check_next(&mut calls, workers);
            }
            let active = calls.iter().filter(|call| call.running.is_some()).count();
            assert_eq!(gate.free_workers(), workers - active);
            assert_eq!(gate.free_places(), places - (calls.len() - active));
        }
        drop(calls);
        assert_eq!(gate.free_workers(), workers);
        assert_eq!(gate.free_places(), places);
    }
}

#[test]
fn consecutive_requests_can_reuse_all_places_across_runtime_threads() {
    let gate = Arc::new(Admission::new(
        8,
        Some(Waiting {
            capacity: 24,
            timeout: Duration::from_secs(10),
        }),
    ));
    std::thread::scope(|scope| {
        for index in 0..4 {
            let gate = gate.clone();
            scope.spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap();
                let group = Group::new(index, 2, 6);
                runtime.block_on(async {
                    let mut clients = tokio::task::JoinSet::new();
                    for _ in 0..8 {
                        let gate = gate.clone();
                        clients.spawn(async move {
                            for _ in 0..256 {
                                let _permit = gate.enter(Some(&group)).await.unwrap();
                                tokio::task::yield_now().await;
                            }
                        });
                    }
                    clients.join_all().await;
                });
            });
        }
    });
    assert_eq!(gate.free_workers(), 8);
    assert_eq!(gate.free_places(), 24);
}

#[test]
fn cancel_and_refill_the_largest_queue_without_skipping_a_caller() {
    // Exercise the configured bound without opening thousands of sockets.
    let capacity = usize::from(u16::MAX);
    let gate = queued(1, capacity);
    let active = gate.try_enter(None).unwrap();
    let enqueue = || {
        let (permit, signal) = gate.request(None, true).unwrap();
        (permit, signal.unwrap())
    };
    let mut pending: Vec<_> = (0..capacity).map(|_| enqueue()).collect();
    assert!(matches!(gate.request(None, true), Err(Busy::Server)));
    let mut keep = false;
    pending.retain(|_| {
        keep = !keep;
        keep
    });
    let missing = capacity / 2;
    assert_eq!(gate.free_places(), missing);
    pending.extend((0..missing).map(|_| enqueue()));
    assert_eq!(gate.free_places(), 0);
    drop(active);
    for (permit, signal) in pending {
        assert!(poll(std::pin::pin!(signal.notified())).is_ready());
        drop(permit);
    }
    assert_eq!(gate.free_workers(), 1);
    assert_eq!(gate.free_places(), capacity);
}
