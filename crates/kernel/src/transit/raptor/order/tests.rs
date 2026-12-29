use super::*;
use std::sync::Barrier;

#[test]
fn the_index_and_fallback_match_enumeration_at_each_second() {
    // All four-run columns over these five clocks, including ties.
    let values = [i32::MIN, -1, 0, 60, i32::MAX];
    let calendar = OrderCache::default().calendar(&[true], values.len().pow(4));
    for position in 0..calendar.patterns {
        let times: [i32; 4] =
            std::array::from_fn(|i| values[position / values.len().pow(i as u32) % values.len()]);
        let indexed = calendar.order(position, 1, times.len(), || !times.is_sorted());
        for ready in [i32::MIN, -2, -1, 0, 1, 59, 60, 61, i32::MAX - 1, i32::MAX] {
            let expected = times
                .iter()
                .enumerate()
                .filter(|&(_, &t)| ready < t && t != i32::MAX)
                .min_by_key(|&(_, &t)| t)
                .map(|(i, _)| i);
            for order in [&indexed, &Order::Scan] {
                assert_eq!(order.first(0, ready, None, &times, |&t| t), expected);
                for (rank, &current) in times.iter().enumerate() {
                    if ready < current && current != i32::MAX {
                        assert_eq!(order.first(0, ready, Some(rank), &times, |&t| t), expected);
                    }
                }
            }
        }
    }
}

#[test]
fn readers_share_an_order_and_only_initialize_used_columns_once() {
    let cache = OrderCache::default();
    let checks = AtomicUsize::new(0);
    let reads = AtomicUsize::new(0);
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                let cal = cache.calendar(&[true, false], 2);
                let order = cal.order(1, 3, 4, || {
                    checks.fetch_add(1, Ordering::Relaxed);
                    true
                });
                let choice = order.first(1, 9, None, &[18, 8, 12, 12], |&time| {
                    reads.fetch_add(1, Ordering::Relaxed);
                    time
                });
                assert_eq!(choice, Some(2));
            });
        }
    });
    assert_eq!(checks.load(Ordering::Relaxed), 1);
    assert_eq!(reads.load(Ordering::Relaxed), 4);
    let cal = cache.calendar(&[true, false], 2);
    let Order::Indexed(columns) = cal.order(1, 3, 4, || unreachable!()) else {
        panic!("no shared column");
    };
    assert!(columns[0].get().is_none());
    assert!(columns[2].get().is_none());
}

#[test]
fn changing_service_or_layer_cannot_reuse_old_ranks() {
    let cache = OrderCache::default();
    let original = cache.calendar(&[true, false], 1);
    let old = original.order(0, 1, 3, || true);
    let read = |o: &Order, trips: &[i32]| o.first(0, 5, None, trips, |&time| time);
    assert_eq!(read(&old, &[10, 7, 9]), Some(1));
    let derived = cache.clone().calendar(&[true, false], 1);
    assert_eq!(read(&derived.order(0, 1, 3, || true), &[9, 8, 7]), Some(2));
    let next = cache.calendar(&[false, true], 1);
    assert_eq!(read(&next.order(0, 1, 2, || false), &[6, 9]), Some(0));
    let again = cache.calendar(&[true, false], 1);
    assert!(!Arc::ptr_eq(&again, &original));
    assert_eq!(read(&old, &[10, 7, 9]), Some(1));
    assert_eq!(read(&again.order(0, 1, 3, || true), &[10, 7, 9]), Some(1));
}

#[test]
fn reserve_whole_columns_and_fall_back_without_losing_trips() {
    let needed = 2 * (size_of::<Column>() + 3 * size_of::<Entry>());
    let cal = Calendar {
        patterns: 4,
        remaining: AtomicUsize::new(needed),
        ..Default::default()
    };
    assert!(matches!(cal.order(0, 2, 3, || false), Order::Natural));
    assert!(matches!(
        cal.order(1, usize::MAX, usize::MAX, || true),
        Order::Scan
    ));
    assert!(matches!(cal.order(2, 2, 3, || true), Order::Indexed(_)));
    assert_eq!(cal.remaining.load(Ordering::Relaxed), 0);
    let order = cal.order(3, 2, 3, || true);
    assert!(matches!(order, Order::Scan));
    assert_eq!(order.first(0, 0, None, &[3, 2, 1], |&time| time), Some(2));

    let huge = OrderCache::default().calendar(&[true], usize::MAX);
    assert!(matches!(huge.order(0, 2, 3, || true), Order::Scan));
    assert!(matches!(huge.order(1, 2, 3, || false), Order::Natural));
}
