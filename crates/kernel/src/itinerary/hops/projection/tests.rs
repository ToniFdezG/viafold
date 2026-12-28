use super::*;

// Original full scan, including fraction evaluation before comparison.
fn exhaustive(line: &[Point], p: Point) -> Option<Loc> {
    let mut distance = f64::MAX;
    let mut best = None;
    for (i, s) in line.windows(2).enumerate() {
        let d = point_to_segment(p, s[0], s[1]);
        let frac = segment_fraction(p, s[0], s[1]);
        if d < distance {
            distance = d;
            best = Some(Loc::new(i as i64, frac));
        }
    }
    best
}

fn compare(line: &[Point], queries: &[Point]) {
    let mut x = Projector::new(line, queries.len());
    for &p in queries {
        let expected = exhaustive(line, p);
        let found = x.locate(p);
        assert_eq!(
            found.map(|l| (l.seg, l.frac.to_bits())),
            expected.map(|l| (l.seg, l.frac.to_bits()))
        );
    }
}

#[test]
fn revisiting_an_earlier_segment_wins_the_first_equal_match() {
    let out: Vec<_> = (0..128).map(|i| [i as f64, 0.]).collect();
    let line: Vec<_> = out
        .iter()
        .chain(out.iter().rev())
        .copied()
        .chain([[0., 3.], [127., 3.]])
        .collect();
    let mut idx = Projector::new(&line, 3);
    assert!(!idx.boxes.is_empty());
    assert_eq!(idx.locate([111., 3.]).unwrap().seg, 256);
    assert_eq!(idx.locate([2.5, 1.5]).unwrap().seg, 2);
    assert_eq!(idx.locate([127., 0.]).unwrap().seg, 127);
    compare(
        &line,
        &[
            [0., 0.],
            [48., -1.],
            [32., 0.],
            [102., 3.],
            [64.2, 0.],
            [0.2, 1.5],
        ],
    );
}

#[test]
fn arbitrary_stops_loops_and_degenerate_lines_match_all_fraction_bits() {
    let mut state = 0x9abcde12u32;
    let mut draw = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        f64::from(state) / f64::from(u32::MAX) - 0.5
    };
    for n in [0, 1, 2, 47, 48, 49, 63, 64, 65, 161, 2051] {
        for scale in [1e-10, 1e-3, 1., 1e6] {
            let mut line = Vec::new();
            for i in 0..n {
                let p = if i % 7 == 6 {
                    line[i - 1]
                } else {
                    [scale * draw(), scale * draw()]
                };
                line.push(p);
            }
            let mut points = vec![[0., 0.], [0., 1.], [1e100, 2.]];
            points.extend(line.iter().copied().take(17));
            points.extend((0..129).map(|_| [scale * draw(), scale * draw()]));
            compare(&line, &points);
        }
    }
}

#[test]
fn huge_coordinates_and_almost_zero_lengths_use_the_safe_path() {
    for far in [1e-120, 1e11, f64::INFINITY] {
        let mut line = [[0., 0.]; 128];
        line[36] = [far, 0.];
        assert!(Projector::new(&line, 5).boxes.is_empty());
        compare(&line, &[[0., 0.], [100., 1.], [1e-112, 3.], [far, 1.]]);
    }
    let line = vec![[0., 1.]; MAX_BOXES * MIN_WIDTH + 2];
    let x = Projector::new(&line, 10);
    assert!(!x.boxes.is_empty() && x.boxes.len() <= MAX_BOXES);
}
