use super::*;

fn fare(price: i32, expiry: i32) -> FareBounds {
    FareBounds {
        paid: price,
        value: 1000,
        number: 2,
        expiration: expiry,
    }
}

#[test]
fn matching_a_trip_requires_the_current_rank_and_pattern() {
    let token = CancelToken::new();
    let mut offers = Offers::default();
    let price = fare(1500, 60);
    for (count, order) in [
        (100_000, &[7, 42, 99_999][..]),
        (43, &[42, 7]),
        (1, &[0]),
        (8, &[7, 3]),
    ] {
        offers.start(count, &token).unwrap();
        for &rank in order {
            assert_eq!(offers.covered(rank, price, &token), Ok(false));
            assert_eq!(offers.covered(rank, price, &token), Ok(true));
        }
        assert_eq!(offers.used, order.len());
        assert_eq!(offers.rows.len(), 3);
        assert!(offers.rows.iter().all(|row| row.others.capacity() == 0));
    }
}

#[test]
fn decisions_match_all_previous_offers_before_pruning() {
    let token = CancelToken::new();
    let mut offers = Offers::default();
    let mut seed = 41_u32;
    let mut draw = |range| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) % range) as i32
    };
    for count in [1, 21, 2, 400, 17] {
        let mut history = vec![Vec::new(); count];
        offers.start(count, &token).unwrap();
        for i in 0..4096 {
            let rank = draw(count as u32) as usize;
            let mut next = fare(1100 + draw(600), draw(300));
            next.value = draw(1001);
            next.number = draw(4);
            let earlier = &mut history[rank];
            if i % 7 == 0 {
                next = earlier.last().copied().unwrap_or(next);
            }
            let expected = earlier.iter().any(|first| fare_no_worse(first, &next));
            assert_eq!(offers.covered(rank, next, &token), Ok(expected));
            earlier.push(next);
        }
    }
}

#[test]
fn large_frontiers_can_stop_and_release_their_allocations() {
    let token = CancelToken::new();
    let stopped = CancelToken::new();
    stopped.cancel();
    let mut offers = Offers::default();
    offers.start(RECORDS_PER_CHECK, &token).unwrap();
    // Increasing price buys later expiry. No earlier offer dominates.
    for i in 0..=RECORDS_PER_CHECK as i32 {
        assert_eq!(offers.covered(0, fare(1100 + i, i), &token), Ok(false));
    }
    assert_eq!(offers.rows[0].others.len(), RECORDS_PER_CHECK);
    assert_eq!(
        offers.covered(0, fare(1000, 1000), &stopped),
        Err(RouteError::Cancelled)
    );
    for rank in 1..RECORDS_PER_CHECK {
        assert_eq!(offers.covered(rank, fare(1500, 120), &token), Ok(false));
    }
    assert_eq!(offers.start(1, &stopped), Err(RouteError::Cancelled));
    offers.start(1, &token).unwrap();
    assert_eq!(offers.rows[0].others.capacity(), 0);
    assert_eq!(offers.covered(0, fare(1100, 0), &token), Ok(false));
}

#[test]
fn one_offer_can_replace_several_incomparable_fares() {
    let token = CancelToken::new();
    let mut offers = Offers::default();
    offers.start(2, &token).unwrap();
    for i in 1..=16 {
        assert_eq!(offers.covered(1, fare(1000 + i, i), &token), Ok(false));
    }
    assert_eq!(offers.covered(1, fare(1000, 17), &token), Ok(false));
    assert!(offers.rows[0].others.is_empty());
    assert_eq!(offers.covered(1, fare(1001, 16), &token), Ok(true));
}
