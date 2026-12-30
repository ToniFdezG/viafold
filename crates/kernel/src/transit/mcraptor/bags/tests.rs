//! Compare the slot pool with independent lists indexed by stop.
use super::*;

fn entry(id: u32, time: i32, paid: i32) -> Entry {
    Entry {
        id,
        time,
        round: (id % 4) as i32,
        paid,
        consumed: paid,
        value: 0,
        expiration: 0,
        number: 0,
    }
}

/// Literal removal preserves ties and the order of the unexamined suffix.
fn insert(list: &mut Vec<Entry>, next: Entry) -> bool {
    let mut i = 0;
    while i < list.len() {
        if fare_better_or_equal(&list[i], &next) {
            return false;
        }
        if fare_better_or_equal(&next, &list[i]) {
            list.remove(i);
        } else {
            i += 1;
        }
    }
    list.push(next);
    true
}

#[test]
fn every_insertion_preserves_both_lists_even_with_wrapped_charges() {
    let mut bags = Bags::default();
    bags.prepare(1);
    let mut best = Vec::new();
    let mut alightings = Vec::new();
    let mut state = 17_u32;
    let mut sample = |n: u32| {
        state = state.wrapping_mul(16_807).wrapping_add(1);
        (state % n) as i32
    };
    for id in 0..4096 {
        let charges = [i32::MIN, 0, 100, 200, 300, i32::MAX];
        let paid = charges[sample(charges.len() as u32) as usize];
        let value = sample(3) * 100;
        let next = Entry {
            value,
            consumed: paid.wrapping_sub(value),
            expiration: sample(5),
            number: sample(4),
            ..entry(id, sample(60), paid)
        };
        let ridden = sample(3) != 0;
        let accepts = insert(&mut best, next);
        let alights = ridden && insert(&mut alightings, next);
        assert_eq!(bags.add(0, next, ridden), accepts || alights);
        assert_eq!(bags.active()[0].best, best);
        assert_eq!(bags.alightings(0), alightings);
        if id % 37 == 36 {
            bags.reset(&mut [(0, 0)], &CancelToken::new()).unwrap();
            best.clear();
            alightings.clear();
        }
    }
}

#[test]
fn reuse_a_smaller_subset_after_growth_interruption_and_reordering() {
    let count = RECORDS_PER_CHECK * 3 + 1;
    let mut bags = Bags::default();
    bags.prepare(count);
    let mut ranges = vec![(0, 0); count];
    let running = CancelToken::new();
    let stopped = CancelToken::new();
    stopped.cancel();
    for used in [0, 1, count, 3, 0, count, 7] {
        let order = (0..used).map(|i| ((i * 3 + used) % count) as u32);
        for (i, stop) in order.clone().enumerate() {
            let from_vehicle = entry(i as u32, 90, 200);
            assert!(bags.add(stop, from_vehicle, true));
            assert!(!bags.add(stop, entry(40, 90, 200), true));
            assert!(bags.add(stop, entry(41, 60, 100), false));
            assert_eq!(bags.alightings(stop as usize), [from_vehicle]);
            ranges[stop as usize] = (1, 2);
        }
        assert!(bags.active().iter().map(|b| b.stop).eq(order));
        if used == count {
            assert_eq!(
                bags.reset(&mut ranges, &stopped),
                Err(RouteError::Cancelled)
            );
        }
        bags.reset(&mut ranges, &running).unwrap();
        assert!(ranges.iter().all(|&r| r == (0, 0)));
        assert!(bags.active().is_empty());
        assert!(bags.index.iter().all(|&id| id == Bags::MISSING));
        assert!(bags
            .ordered
            .iter()
            .all(|b| b.best.is_empty() && b.alightings.is_empty()));
    }
    assert_eq!(bags.ordered.len(), count);
    bags.prepare(1);
    assert!(bags.ordered.is_empty());
    assert_eq!(bags.index, [Bags::MISSING]);
}

#[test]
fn large_frontiers_can_grow_again_without_retaining_their_capacity() {
    let mut bags = Bags::default();
    bags.prepare(3);
    for stop in [0, 2, 1, 0] {
        for i in 0..512 {
            assert!(bags.add(stop, entry(i, i as i32, 512 - i as i32), true));
        }
        assert_eq!(bags.alightings(stop as usize).len(), 512);
        bags.reset(&mut [(0, 0); 3], &CancelToken::new()).unwrap();
        assert_eq!(bags.ordered.len(), 1);
        let slot = &bags.ordered[0];
        assert!(slot.best.capacity() <= 2 && slot.alightings.capacity() <= 2);
    }
}
