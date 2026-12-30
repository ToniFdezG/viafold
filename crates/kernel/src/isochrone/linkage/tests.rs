use super::*;
use crate::test_support::transfer_network;

#[test]
fn a_cancelled_reader_cannot_use_an_already_linked_grid() {
    let net = transfer_network();
    let grid = WebMercatorGrid::for_network(&net, 10).unwrap();
    let read = |cancel: &CancelToken| grid_links(net.street(), &grid, Mode::Walk, 2, cancel);
    let links = read(&CancelToken::new()).unwrap();
    let expired = CancelToken::new();
    expired.cancel();
    assert!(matches!(read(&expired), Err(RouteError::Cancelled)));
    assert!(Arc::ptr_eq(&links, &read(&CancelToken::new()).unwrap()));
}

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(5);

fn grid_at(west: i32) -> Key {
    Key {
        grid: WebMercatorGrid::new(west, 0, 3, 1, 10).unwrap(),
        mode: Mode::Walk,
    }
}

fn links() -> Links {
    Arc::new(vec![None; 3])
}

/// Count holders of a pending result while the builder is blocked.
/// The table owns the first reference.
fn wait_for_readers(cache: &Cache, key: Key, readers: usize) {
    let end = Instant::now() + LIMIT;
    loop {
        if cache
            .lock()
            .pending
            .iter()
            .any(|(k, r)| *k == key && Arc::strong_count(r) > readers)
        {
            break;
        }
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
}

#[test]
fn one_builder_prepares_a_cold_grid_and_other_modes_remain_available() {
    for limit in [bytes_of(2), MAX_BYTES] {
        let cache = Cache::new(limit);
        let key = grid_at(1);
        let cancel = CancelToken::new();
        let called = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let (entered, started) = mpsc::channel();
            let (release, hold) = mpsc::channel();
            let producer = scope.spawn(|| {
                cache.get_or_link(key, &cancel, move || {
                    entered.send(()).unwrap();
                    hold.recv_timeout(LIMIT).unwrap();
                    Ok(links())
                })
            });
            started.recv_timeout(LIMIT).unwrap();
            let readers: Vec<_> = (0..12)
                .map(|_| {
                    scope.spawn(|| {
                        cache.get_or_link(key, &cancel, || {
                            called.fetch_add(1, Ordering::Relaxed);
                            Ok(links())
                        })
                    })
                })
                .collect();
            wait_for_readers(&cache, key, readers.len());
            let other = Key {
                mode: Mode::Bicycle,
                ..key
            };
            let separate = cache.get_or_link(other, &cancel, || Ok(links())).unwrap();
            let copy = cache.clone();
            assert!(copy.lock().pending.is_empty());
            if limit >= bytes_of(3) {
                assert!(Arc::ptr_eq(
                    &separate,
                    &copy.get_or_link(other, &cancel, || unreachable!()).unwrap()
                ));
            } else {
                assert!(copy.lock().ready.is_empty());
            }
            release.send(()).unwrap();
            let result = producer.join().unwrap().unwrap();
            assert!(!Arc::ptr_eq(&separate, &result));
            for reader in readers {
                assert!(Arc::ptr_eq(&result, &reader.join().unwrap().unwrap()));
            }
        });
        assert!(cache.lock().pending.is_empty());
        assert_eq!(called.load(Ordering::Relaxed), 0);
        assert_eq!(cache.lock().ready.is_empty(), limit < bytes_of(3));
    }
}

#[test]
fn a_waiter_can_leave_while_another_takes_over_cancelled_work() {
    let cache = Cache::default();
    let key = grid_at(0);
    let owner = CancelToken::new();
    let quitter = CancelToken::new();
    let expected = links();
    std::thread::scope(|scope| {
        let (entered, started) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let producer = scope.spawn(|| {
            cache.get_or_link(key, &owner, move || {
                entered.send(()).unwrap();
                hold.recv_timeout(LIMIT).unwrap();
                Ok(links())
            })
        });
        started.recv_timeout(LIMIT).unwrap();
        let waiting = scope.spawn(|| cache.get_or_link(key, &quitter, || unreachable!()));
        let takeover = scope
            .spawn(|| cache.get_or_link(key, &CancelToken::new(), || Ok(Arc::clone(&expected))));
        wait_for_readers(&cache, key, 2);
        quitter.cancel();
        assert!(matches!(
            waiting.join().unwrap(),
            Err(RouteError::Cancelled)
        ));
        assert_eq!(cache.lock().pending.len(), 1);
        assert!(cache.lock().ready.is_empty());
        owner.cancel();
        release.send(()).unwrap();
        assert!(matches!(
            producer.join().unwrap(),
            Err(RouteError::Cancelled)
        ));
        assert!(Arc::ptr_eq(&expected, &takeover.join().unwrap().unwrap()));
    });
    let other = cache
        .get_or_link(key, &CancelToken::new(), || unreachable!())
        .unwrap();
    assert!(Arc::ptr_eq(&expected, &other));
}

#[test]
fn a_failed_or_unwinding_builder_does_not_consume_a_slot() {
    let cache = Cache::default();
    let key = grid_at(7);
    let cancel = CancelToken::new();
    assert!(matches!(
        cache.get_or_link(key, &cancel, || Err(RouteError::Invalid("failed".into()))),
        Err(RouteError::Invalid(_))
    ));
    assert!(std::panic::catch_unwind(
        || cache.get_or_link(key, &cancel, || panic!("interrupted builder"))
    )
    .is_err());
    assert!(cache.lock().pending.is_empty());
    assert!(cache.lock().ready.is_empty());
    assert!(cache.get_or_link(key, &cancel, || Ok(links())).is_ok());
}

#[test]
fn lru_eviction_preserves_the_most_recent_grid_and_live_readers() {
    let cache = Cache::default();
    let cancel = CancelToken::new();
    let read = |id| {
        cache
            .get_or_link(grid_at(id), &cancel, || Ok(links()))
            .unwrap()
    };
    let held = (0..MAX_ENTRIES as i32).map(read).collect::<Vec<_>>();
    assert!(Arc::ptr_eq(&read(0), &held[0]));
    drop(read(42));
    assert_eq!(cache.lock().ready.len(), MAX_ENTRIES);
    assert!(Arc::ptr_eq(&read(0), &held[0]));
    assert!(!Arc::ptr_eq(&read(1), &held[1]));
    assert_eq!(held[1].len(), 3);
}
#[test]
fn a_new_entry_can_evict_several_old_grids_to_meet_the_byte_limit() {
    let cache = Cache::new(bytes_of(6));
    let cancel = CancelToken::new();
    for x in 0..2 {
        cache
            .get_or_link(grid_at(x), &cancel, || Ok(links()))
            .unwrap();
    }
    assert_eq!(cache.lock().ready.len(), 2);
    let larger = Key {
        grid: WebMercatorGrid::new(0, 0, 4, 1, 10).unwrap(),
        mode: Mode::Walk,
    };
    cache
        .get_or_link(larger, &cancel, || Ok(Arc::new(vec![None; 4])))
        .unwrap();
    let state = cache.lock();
    assert_eq!(state.ready.len(), 1);
    assert_eq!(state.ready[0].0, larger);
}

#[test]
fn waiting_for_a_new_key_is_bounded_and_does_not_block_completed_entries() {
    let cache = Cache::default();
    let cancel = CancelToken::new();
    let existing = cache
        .get_or_link(grid_at(99), &cancel, || Ok(links()))
        .unwrap();
    let (admitted, entered) = mpsc::channel();
    let next = CancelToken::new();
    let mut tasks = Vec::new();
    for id in 0..MAX_ENTRIES {
        let (end, wait) = mpsc::channel::<()>();
        tasks.push((id as i32, end, wait));
    }
    std::thread::scope(|scope| {
        let mut releases = Vec::new();
        for (id, end, wait) in tasks {
            let tx = admitted.clone();
            releases.push(end);
            let cache = &cache;
            let cancel = &cancel;
            scope.spawn(move || {
                cache
                    .get_or_link(grid_at(id), cancel, || {
                        tx.send(()).unwrap();
                        wait.recv_timeout(LIMIT).unwrap();
                        Ok(links())
                    })
                    .unwrap()
            });
        }
        for _ in 0..MAX_ENTRIES {
            entered.recv_timeout(LIMIT).unwrap();
        }
        assert_eq!(cache.lock().pending.len(), MAX_ENTRIES);
        let hit = cache
            .get_or_link(grid_at(99), &cancel, || unreachable!())
            .unwrap();
        assert!(Arc::ptr_eq(&existing, &hit));
        let cancelled = scope.spawn(|| cache.get_or_link(grid_at(100), &next, || unreachable!()));
        next.cancel();
        assert!(matches!(
            cancelled.join().unwrap(),
            Err(RouteError::Cancelled)
        ));
        assert_eq!(cache.lock().pending.len(), MAX_ENTRIES);
        for end in releases {
            end.send(()).unwrap();
        }
    });
    assert!(cache.lock().pending.is_empty());
    assert!(cache
        .get_or_link(grid_at(100), &cancel, || Ok(links()))
        .is_ok());
}

#[test]
fn formatting_does_not_hold_the_grid_directory_lock() {
    use std::fmt::Write;

    struct Inspect<'a>(&'a Cache);
    impl Write for Inspect<'_> {
        fn write_str(&mut self, _: &str) -> std::fmt::Result {
            assert!(self.0.state.try_lock().is_ok());
            Ok(())
        }
    }

    let cache = Cache::default();
    cache
        .get_or_link(grid_at(4), &CancelToken::new(), || Ok(links()))
        .unwrap();
    write!(Inspect(&cache), "{cache:?}").unwrap();
    let report = format!("{cache:?}");
    assert!(report.contains("3 cells"));
}
