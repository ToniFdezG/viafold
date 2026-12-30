use super::*;
use std::cell::Cell;

fn check<const N: usize>(rows: &[[i32; N]], limits: &[i32]) {
    let index = Departures::new(rows, N, |t| t, &CancelToken::new()).unwrap();
    assert_eq!(
        index.through.len(),
        (rows.len().saturating_sub(1) / GROUP) * N
    );
    for pos in 0..N {
        for &earliest in limits {
            let expected = rows
                .iter()
                .enumerate()
                .find_map(|(i, t)| (t[pos] > earliest).then_some((i, t[pos])));
            for hint in [0, rows.len() / 2, rows.len().saturating_sub(1)] {
                let read = Cell::new(0);
                let actual = index.first_later(rows, N, pos, earliest, hint, |t| {
                    read.set(read.get() + 1);
                    t[pos]
                });
                assert_eq!(actual, expected, "position {pos}, threshold {earliest}");
                assert!(read.get() <= GROUP);
            }
        }
    }
}

#[test]
fn the_first_later_trip_keeps_pattern_order_across_blocks() {
    let mut row = vec![[70]; RECORDS_PER_CHECK * 3 + 1];
    check(&row, &[70]);
    for i in (0..row.len()).rev() {
        row[i] = [72];
        check(&row, &[69, 70, 71, 72]);
        row[i] = [71];
    }
}

#[test]
fn all_short_orders_include_equal_and_extreme_clocks() {
    let clocks = [i32::MIN, -1, 0, 60, i32::MAX];
    let mut rows = [[0]; 6];
    for mut id in 0..clocks.len().pow(rows.len() as u32) {
        for row in &mut rows {
            row[0] = clocks[id % clocks.len()];
            id /= clocks.len();
        }
        check(&rows, &clocks);
    }
}

#[test]
fn every_tail_length_keeps_crossings_separate_by_position() {
    let mut rows = Vec::new();
    let mut thresholds = vec![i32::MIN, i32::MAX];
    for i in 0..GROUP as i32 * 17 {
        let times = [2 * i, 200 - i, i % 7 - 3, 10 * (i % 3) + i, 4];
        check(&rows, &thresholds);
        rows.push(times);
        for t in times {
            thresholds.extend([t - 1, t, t + 1]);
        }
        thresholds.sort_unstable();
        thresholds.dedup();
    }
}

#[test]
fn construction_stops_during_either_dimension() {
    let token = CancelToken::new();
    token.cancel();
    assert!(matches!(
        Departures::new(&[] as &[i32], 1, |_| unreachable!(), &token),
        Err(RouteError::Cancelled)
    ));

    for n in [1, RECORDS_PER_CHECK * 3] {
        let token = CancelToken::new();
        let times = vec![0; n];
        let count = Cell::new(0);
        let visits = vec![(); RECORDS_PER_CHECK * 3];
        let result = Departures::new(
            &visits,
            n,
            |_| {
                count.set(count.get() + 1);
                if count.get() == 2 {
                    token.cancel();
                }
                &times
            },
            &token,
        );
        assert!(matches!(result, Err(RouteError::Cancelled)));
        assert!(count.get() <= if n == 1 { RECORDS_PER_CHECK } else { 2 });
    }
}

#[test]
fn oversized_indices_fail_before_reading_trips() {
    for groups in [1, 2] {
        let trips = vec![(); groups * GROUP + 1];
        let result = Departures::new(&trips, usize::MAX, |_| unreachable!(), &CancelToken::new());
        assert!(matches!(result, Err(RouteError::Invalid(_))));
    }
}
