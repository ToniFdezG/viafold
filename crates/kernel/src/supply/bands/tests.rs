//! Compare the compressed calculation with an explicit multiset of departures.
use super::*;

#[test]
fn arbitrary_periods_match_expansion_including_simultaneous_and_negative_times() {
    let mut seed = 0x9d37ab1c_u32;
    let mut draw = |n: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed % n
    };
    for _ in 0..2048 {
        let start = draw(25) as i32 - 12;
        let end = start + 1 + draw(130) as i32;
        let mut group = Group::default();
        let mut dep = Vec::new();
        let mut durations = Vec::new();
        for i in 0..1 + draw(14) {
            let count = 1 + draw(25);
            let series = Series {
                pattern: i,
                trip: 0,
                first: draw(80) as i32 - 40,
                step: if count == 1 { 0 } else { (draw(10) + 1) as i32 },
                count,
                running: draw(5000) as i32,
                headway_only: false,
                estimated: false,
            };
            for _ in 0..1 + draw(2) {
                for k in 0..count {
                    let clock = series.first + k as i32 * series.step;
                    if (start..end).contains(&clock) {
                        dep.push(clock);
                        durations.push(series.running);
                    }
                }
                if let Some(part) = series.clip(start, end) {
                    group.add(part);
                }
            }
        }
        let n = dep.len();
        assert_eq!(group.trips as usize, n);
        if n == 0 {
            continue;
        }
        dep.sort_unstable();
        durations.sort_unstable();
        let max = dep.windows(2).map(|p| i64::from(p[1] - p[0])).max();
        assert_eq!(
            group.departures(&CancelToken::new()).unwrap(),
            (dep[0], dep[n - 1], max)
        );
        let times = [1, 5, 9].map(|fraction| {
            let p = n * fraction;
            if p % 10 == 0 {
                f64::from(durations[p / 10 - 1] + durations[p / 10]) / 2.
            } else {
                f64::from(durations[p / 10])
            }
        });
        assert_eq!(
            group.timing(),
            (times, durations.into_iter().map(i64::from).sum())
        );
    }
}
