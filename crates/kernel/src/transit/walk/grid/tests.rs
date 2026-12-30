//! Compare each sample with an independent, single-origin search.
use super::*;
use crate::isochrone::linkage::grid_links;
use crate::transit::raptor::UNREACHED;
use crate::Mode;

#[test]
fn clipping_disjoint_rows_preserves_each_cell() {
    for h in 1..=4 {
        for w in 1..=6 {
            for top in 0..h {
                for left in 0..w {
                    let window = Window {
                        width: w,
                        x0: left,
                        x1: (left + 2).min(w - 1),
                        y0: top,
                        y1: (top + 1).min(h - 1),
                    };
                    let all = (0..w * h)
                        .filter(|i| {
                            (left..=window.x1).contains(&(i % w))
                                && (top..=window.y1).contains(&(i / w))
                        })
                        .collect::<Vec<_>>();
                    for a in 0..w * h {
                        for b in a + 1..=w * h {
                            let tile = a..b;
                            let expected: Vec<_> =
                                all.iter().copied().filter(|i| tile.contains(i)).collect();
                            let actual: Vec<_> = window.rows(&tile).flatten().collect();
                            assert!(window.overlaps(&tile) || expected.is_empty());
                            assert_eq!(actual, expected);
                            assert_eq!(
                                window.complete_size(&tile),
                                (actual == all).then_some(all.len())
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn direct_times_and_per_draw_horizons_stay_private_across_origins() {
    let net = crate::test_support::transfer_network();
    let layer = net.transit().unwrap();
    let p = TransitParams {
        max_walk_time: 5,
        max_trip_duration: 10,
        n_threads: 4,
        ..Default::default()
    };
    let grid = WebMercatorGrid::for_network(&net, 10).unwrap();
    let links = grid_links(net.street(), &grid, Mode::Walk, 1, &p.cancel).unwrap();
    let n = layer.n_stops();
    let one = WalkGrid::new(net.street(), layer, grid, links.clone(), 1, 1000, &p);
    let many = WalkGrid::new(net.street(), layer, grid, links, 8, 1000, &p);
    assert!(one.walks.is_none());
    assert!(many.walks.is_some());
    let run = |grid: &WalkGrid, first: i32, budget: usize| {
        let mut times = StopTimes::default();
        times.reset(n, 4);
        for (i, start) in [first, first + 1, 599].into_iter().enumerate() {
            times.set_iteration(i, &vec![start; n]);
        }
        let direct: Vec<_> = (0..grid.grid.n_cells())
            .map(|i| if i % 7 == 0 { first / 2 } else { UNREACHED })
            .collect();
        let mut output = Vec::new();
        grid.run_blocks(&times, &direct, budget, &mut |i, tt| {
            assert_eq!(4 * i, output.len());
            assert_eq!(tt[3], direct[i]);
            output.extend_from_slice(tt);
        })
        .unwrap();
        output
    };
    for first in [301, 300, 299, 599, 89, 600, 0, 300, 301] {
        let expected = run(&one, first, usize::MAX);
        for budget in [2, 13, 27, 64, usize::MAX] {
            assert_eq!(run(&many, first, budget), expected);
        }
    }
}

#[test]
fn only_full_duration_complete_envelopes_can_prime_a_walk() {
    let net = crate::test_support::transfer_network();
    let layer = net.transit().unwrap();
    let p = TransitParams {
        max_walk_time: 5,
        max_trip_duration: 10,
        n_threads: 4,
        ..Default::default()
    };
    let grid = WebMercatorGrid::for_network(&net, 10).unwrap();
    let links = grid_links(net.street(), &grid, Mode::Walk, 1, &p.cancel).unwrap();
    let linked = WalkGrid::new(net.street(), layer, grid, links, 5, 1000, &p);
    let visit = |first, tile: Range<usize>| {
        let mut scratch = None;
        let mut hits = Vec::new();
        linked
            .visit(0, first, &tile, &mut scratch, |hit| hits.push(hit))
            .unwrap();
        (scratch.is_some(), hits)
    };
    let full = 0..grid.n_cells();
    let narrow = visit(301, full.clone());
    assert!(narrow.0);
    let original = visit(300, full.clone());
    assert!(original.0 && !original.1.is_empty());
    assert_eq!(
        narrow.1,
        original
            .1
            .iter()
            .copied()
            .filter(|h| h.seconds < 299)
            .collect::<Vec<_>>()
    );
    assert_eq!(visit(299, full.clone()), (false, original.1.clone()));
    let at = original.1[0].cell as usize;
    assert_eq!(visit(300, at..at + 1), (true, vec![original.1[0]]));
    assert_eq!(visit(301, full.clone()), narrow);
    assert_eq!(visit(0, full), (false, original.1));
}
