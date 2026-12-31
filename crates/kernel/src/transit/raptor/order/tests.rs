use super::*;
use crate::transit::events::EventTimes;
use std::sync::Barrier;

fn calls(start: i32, arrival: i32, departure: i32, end: i32) -> EventTimes {
    EventTimes::new(vec![start, arrival, end], vec![start, departure, end])
}

// The first two vehicles swap arrival order but leave in order after
// dwelling. The last vehicle can follow the first in the same scan.
fn crossing() -> [EventTimes; 4] {
    [
        calls(1, 11, 15, 20),
        calls(2, 10, 16, 19),
        calls(3, 12, 16, 24),
        calls(4, 13, 14, 18),
    ]
}

fn selected(calendar: &Calendar, runs: &[EventTimes]) -> Arc<Plan> {
    let mut clocks: Vec<_> = runs.iter().map(EventTimes::clocks).collect();
    let order = calendar
        .order(0, 3, &mut clocks, &CancelToken::default())
        .unwrap();
    let Order::Split(plan) = order else {
        panic!("expected separate scans")
    };
    assert_eq!(&*plan.ranks, &[0, 2, 1, 3]);
    assert_eq!(&*plan.cuts, &[2, 3]);
    assert_eq!(
        clocks.iter().map(|t| t.arrival(0)).collect::<Vec<_>>(),
        [1, 3, 2, 4]
    );
    plan
}

#[test]
fn arrivals_and_boarding_prefixes_are_ordered_in_every_group() {
    let runs = [
        calls(1, 10, 13, 21),
        calls(2, 9, 13, 21),
        calls(2, 10, 11, 21),
        calls(2, 10, 13, 20),
        calls(2, 10, 13, 21),
    ];
    // Include repeated trips, ties, different input orders and crossings
    // caused only by arrival or only by departure during a dwell.
    for n in 0..runs.len().pow(4) {
        let original: [_; 4] =
            std::array::from_fn(|i| runs[n / runs.len().pow(i as u32) % runs.len()].clocks());
        let order = Order::build(3, &original, &CancelToken::default()).unwrap();
        let indices: Vec<_> = match &order {
            Order::Natural(_) => (0..4).collect(),
            Order::Interleaved(_) => {
                for pos in 0..3 {
                    let mut latest = i32::MIN;
                    let mut previous = i32::MIN;
                    for (i, trip) in original.iter().enumerate() {
                        let time = trip.departures(3)[pos];
                        latest = latest.max(time);
                        assert_eq!(time.max(previous), latest);
                        if i > 0 {
                            assert!(original[i - 1].arrival(pos) <= trip.arrival(pos));
                        }
                        previous = time;
                    }
                }
                continue;
            }
            Order::Split(p) => p.ranks.to_vec(),
            Order::Scan(_) => panic!("four trips fit the comparison budget"),
        };
        let mut sorted = indices.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, [0, 1, 2, 3]);
        for (i, pair) in indices.windows(2).enumerate() {
            if matches!(&order, Order::Split(plan) if plan.cuts.contains(&(i as u32 + 1))) {
                continue;
            }
            assert!(pair[0] < pair[1]);
            let (a, b) = (original[pair[0] as usize], original[pair[1] as usize]);
            for pos in 0..3 {
                assert!(a.arrival(pos) <= b.arrival(pos));
                assert!(a.departures(3)[pos] <= b.departures(3)[pos]);
            }
        }
    }
}

#[test]
fn simultaneous_readers_pin_one_plan_across_calendar_replacement() {
    let cache = OrderCache::default();
    let first = cache.calendar(&[true, false], 1);
    let releases = Barrier::new(8);
    let runs = crossing();
    let plans = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    releases.wait();
                    selected(&cache.calendar(&[true, false], 1), &runs)
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(plans.iter().all(|plan| Arc::ptr_eq(&plans[0], plan)));
    let changed = cache.calendar(&[false, true], 1);
    let same_again = cache.calendar(&[true, false], 1);
    let derived = cache.clone().calendar(&[true, false], 1);
    for other in [&changed, &same_again, &derived] {
        assert!(!Arc::ptr_eq(&plans[0], &selected(other, &runs)));
    }
    assert!(Arc::ptr_eq(&plans[0], &selected(&first, &runs)));
}

#[test]
fn reserve_the_plan_once_and_keep_ties_when_it_does_not_fit() {
    let needed = size_of::<Plan>() + 6 * size_of::<u32>();
    let runs = crossing();
    for space in [needed, needed - 1] {
        let calendar = Calendar {
            patterns: 1,
            remaining: AtomicUsize::new(space),
            ..Default::default()
        };
        let a = selected(&calendar, &runs);
        let b = selected(&calendar, &runs);
        assert_eq!(Arc::ptr_eq(&a, &b), space == needed);
        let slot = calendar.entries.get().unwrap()[0].ready.get().unwrap();
        assert_eq!(slot.is_some(), space == needed);
        assert_eq!(calendar.remaining.load(Ordering::Relaxed), space % needed);
    }
    let huge = OrderCache::default().calendar(&[true], usize::MAX);
    assert!(!Arc::ptr_eq(
        &selected(&huge, &runs),
        &selected(&huge, &runs)
    ));
}

#[test]
fn cancelled_preparation_cannot_publish_a_partial_order() {
    let cal = OrderCache::default().calendar(&[true], 1);
    let runs = crossing();
    let mut clocks: Vec<_> = runs.iter().map(EventTimes::clocks).collect();
    let token = CancelToken::default();
    token.cancel();
    assert!(matches!(
        cal.order(0, 3, &mut clocks, &token),
        Err(RouteError::Cancelled)
    ));
    assert!(cal.entries.get().unwrap()[0].ready.get().is_none());
    let plan = selected(&cal, &runs);
    assert!(Arc::ptr_eq(&plan, &selected(&cal, &runs)));
}
