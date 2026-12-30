//! The fare matrix samples an inclusive last departure. Check every
//! boarding boundary against a literal expansion of short periods.
use super::frequency::next_departure;

#[test]
fn match_individual_departures_before_at_and_after_each_clock() {
    for h in [1, 2, 7, 60, 127] {
        for offset in 0..h {
            for length in [1, h - 1, h, h + 1, 3 * h + 5] {
                for base in [-400_i64, 0, 86_399] {
                    let first = base + i64::from(offset);
                    let end = base + i64::from(length);
                    let runs = (first..=end).step_by(h as usize).collect::<Vec<_>>();
                    for t in (base - 1)..=(end + 1) {
                        let expect = runs.iter().copied().find(|&at| at >= t).map(|at| at as i32);
                        assert_eq!(next_departure(first, end, h, t), expect);
                    }
                }
            }
        }
    }
}

#[test]
fn long_windows_skip_missed_vehicles_without_wrapping_a_clock() {
    let last = i64::from(i32::MAX);
    assert_eq!(next_departure(0, last, 1, last), Some(i32::MAX));
    assert_eq!(next_departure(0, last, 2, last), None);
    assert_eq!(next_departure(last + 1, last + 2, 5, last), None);
    assert_eq!(next_departure(-last, last, 2, last), Some(i32::MAX));
    assert_eq!(next_departure(10, 90, 40, 90), Some(90));
    assert_eq!(next_departure(10, 90, 40, 91), None);
}

#[test]
fn the_first_later_trip_keeps_pattern_order_across_blocks() {
    use super::{first_later, CancelToken, RouteError, RECORDS_PER_CHECK};
    let mut row = vec![70; RECORDS_PER_CHECK * 3 + 1];
    let running = CancelToken::new();
    assert_eq!(first_later(&row, 70, &running), Ok(None));
    let interrupted = CancelToken::new();
    interrupted.cancel();
    assert_eq!(
        first_later(&row, 70, &interrupted),
        Err(RouteError::Cancelled)
    );
    for i in (0..row.len()).rev() {
        row[i] = 72;
        assert_eq!(first_later(&row, 70, &running), Ok(Some(i)));
        row[i] = 71;
    }
}
