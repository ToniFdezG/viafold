//! Hold a reservation without a timetable search to force interleavings.
use super::*;
use std::thread;
use std::time::{Duration, Instant};

fn reserve<'a>(
    cache: &'a Cache,
    cancel: &'a CancelToken,
    allowed: &[bool],
    walks: Option<WalkKey>,
) -> Reservation<'a> {
    let lookup = cache
        .reader(cancel)
        .lookup(allowed, &[true], false, walks)
        .unwrap();
    let Action::Prepare(owner) = lookup.action else {
        panic!("expected an independent build");
    };
    owner
}

fn wait_for_reader(owner: &Reservation<'_>) {
    // The owner and the directory each hold one reference. A third
    // means the waiter has captured the exact job under the lock.
    let limit = Instant::now() + Duration::from_secs(5);
    while Arc::strong_count(&owner.job) < 3 {
        assert!(
            Instant::now() < limit,
            "reader never joined the pending build"
        );
        thread::yield_now();
    }
}

#[test]
fn a_waiter_can_cancel_without_an_alternate_transfer_table() {
    let cache = Cache::default();
    let first = CancelToken::new();
    let owner = reserve(&cache, &first, &[true], None);
    let cancel = CancelToken::with_deadline(Instant::now() + Duration::from_secs(10));
    thread::scope(|scope| {
        let waiter = scope.spawn(|| cache.reader(&cancel).lookup(&[true], &[true], false, None));
        wait_for_reader(&owner);
        cancel.cancel();
        assert!(matches!(waiter.join().unwrap(), Err(RouteError::Cancelled)));
        assert_eq!(cache.lock().pending.len(), 1);
        assert!(!owner.job.done.is_ready());
        assert!(!first.is_cancelled());
    });
    let expired = CancelToken::with_deadline(Instant::now());
    assert!(matches!(
        cache
            .reader(&expired)
            .lookup(&[false], &[true], false, None),
        Err(RouteError::Cancelled)
    ));
}

#[test]
fn a_failed_builder_releases_its_peers_to_retry_with_their_own_token() {
    let cache = Cache::default();
    let first = CancelToken::new();
    let second = CancelToken::with_deadline(Instant::now() + Duration::from_secs(10));
    let owner = reserve(&cache, &first, &[true], None);
    thread::scope(|scope| {
        let waiter = scope.spawn(|| reserve(&cache, &second, &[true], None));
        wait_for_reader(&owner);
        first.cancel();
        drop(owner);
        let replacement = waiter.join().unwrap();
        assert!(!second.is_cancelled());
        assert_eq!(cache.lock().pending.len(), 1);
        drop(replacement);
        assert!(cache.lock().pending.is_empty());
    });
    let unwind = std::panic::catch_unwind(|| {
        let _owner = reserve(&cache, &second, &[true], None);
        panic!("interrupted builder");
    });
    assert!(unwind.is_err());
    assert!(cache.lock().pending.is_empty());
    drop(reserve(&cache, &second, &[true], None));
}

#[test]
fn capacity_limits_do_not_serialize_different_policies_or_discard_slots() {
    let cache = Cache::default();
    let cancel = CancelToken::new();
    let mut group = Vec::new();
    for i in 0..MAX_PENDING {
        group.push(reserve(
            &cache,
            &cancel,
            &[true],
            Some(WalkKey {
                transfer_rate: None,
                walk_mms: 1000,
                max_transfer_mm: i as i32,
            }),
        ));
    }
    let private = |allowed: &[bool]| {
        cache
            .reader(&cancel)
            .lookup(allowed, &[true], false, None)
            .unwrap()
            .action
    };
    assert!(matches!(private(&[true]), Action::Private));
    assert_eq!(cache.lock().pending.len(), MAX_PENDING);
    group.swap_remove(2);
    let last = reserve(&cache, &cancel, &[true], None);
    assert_eq!(cache.lock().pending.len(), MAX_PENDING);
    drop(group);
    drop(last);

    // Combined pending masks exceed the byte limit even with slots left.
    let active = reserve(&cache, &cancel, &[true], None);
    let mask = vec![false; INDEX_BYTES - 1];
    assert!(matches!(private(&mask), Action::Private));
    assert_eq!(cache.lock().pending.len(), 1);
    drop(active);
    assert!(matches!(private(&mask), Action::Prepare(_)));
    assert!(cache.lock().pending.is_empty());
}
#[test]
fn waiters_pin_their_own_result_after_eviction_and_oversized_builds() {
    // The small graph supplies the payload. Synthetic masks exercise
    // the directory independently of the size of the input timetable.
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "service",
            include_bytes!("../../../../../../../tests/fixtures/through.zip"),
        )],
        &Default::default(),
    )
    .unwrap();
    let (layer, data) = graph.transit_parts().unwrap();
    let source = Cache::default();
    let cancel = CancelToken::new();
    let cfg = crate::options::search::index_tests::config();
    let net = Network::new(
        layer,
        &data.transfers,
        &vec![true; layer.n_patterns()],
        &vec![true; layer.n_services()],
        None,
        cfg,
        source.reader(&cancel),
    )
    .unwrap();
    let key = WalkKey {
        transfer_rate: None,
        walk_mms: cfg.walk_mms,
        max_transfer_mm: cfg.max_transfer_mm,
    };
    let cache = Cache::default();
    let rate = reserve(&cache, &cancel, &[true], None);
    let rich = reserve(&cache, &cancel, &[true], Some(key));
    let reader = rich.job.clone();
    rich.publish(&net);
    let rates = Network::for_rates(
        layer,
        &data.transfers,
        &vec![true; layer.n_patterns()],
        &vec![true; layer.n_services()],
        cfg,
        source.reader(&cancel),
    )
    .unwrap();
    assert!(rates.graph.is_none());
    rate.publish(&rates);
    let pinned = reader.done.wait(cache.lock(), &cancel).unwrap().unwrap();
    assert!(pinned.graph.is_some());
    assert!(Arc::ptr_eq(&pinned, cache.lock().current.as_ref().unwrap()));

    let mask = vec![false; INDEX_BYTES - 1];
    let large = reserve(&cache, &cancel, &mask, Some(key));
    let waiting = large.job.clone();
    large.publish(&net);
    let extra = waiting.done.wait(cache.lock(), &cancel).unwrap().unwrap();
    assert!(extra.payload() > INDEX_BYTES);
    assert!(Arc::ptr_eq(&pinned, cache.lock().current.as_ref().unwrap()));
    reserve(&cache, &cancel, &[false], Some(key)).publish(&net);
    assert!(!Arc::ptr_eq(
        &pinned,
        cache.lock().current.as_ref().unwrap()
    ));
    let old = reader.done.wait(cache.lock(), &cancel).unwrap().unwrap();
    assert!(Arc::ptr_eq(&pinned, &old));
}
