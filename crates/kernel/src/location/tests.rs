//! Independently evaluated facility choices. All matrix rows are demand points.
use super::*;
use crate::{CancelToken, DecayFunction};

fn table(rows: &[&[u32]]) -> CostTable {
    let mut builder = MinuteRows::new(rows[0].len()).unwrap();
    for row in rows {
        builder
            .push(&row.iter().copied().map(Some).collect::<Vec<_>>())
            .unwrap();
    }
    builder.finish()
}

#[test]
fn streamed_dense_and_unsorted_sparse_inputs_retain_every_cost() {
    let mut rows = MinuteRows::new(3).unwrap();
    rows.push(&[Some(0), None, Some(3)]).unwrap();
    assert!(rows.push(&[None]).is_err());
    rows.push(&[None, Some(u32::MAX), None]).unwrap();
    let t = rows.finish();
    assert_eq!(t.n_pairs(), 3);
    assert_eq!(t.get(0, 0), Some(0.));
    assert_eq!(t.get(0, 1), None);
    assert_eq!(t.get(1, 1), Some(f64::from(u32::MAX)));
    assert_eq!(t.get(usize::MAX, 0), None);
    assert_eq!(t.get(0, 3), None);
    let s = CostTable::from_pairs(
        2,
        3,
        &[1, 0, 1, 0],
        &[1, 2, 2, 0],
        &[t.max_minutes(), 3., f64::INFINITY, 0.],
    )
    .unwrap();
    assert_eq!(s, t);
    assert_eq!(s.get(0, 2), Some(3.));
    let fractional = CostTable::from_dense(1, 2, &[0.125, f64::NAN]).unwrap();
    assert_eq!(fractional.get(0, 0), Some(0.125));
    assert_eq!(fractional.get(0, 1), None);
    assert!(CostTable::from_pairs(2, 1, &[1, 0, 1], &[0, 0, 0], &[2., 3., 1.]).is_err());
    assert!(CostTable::from_dense(1, 1, &[f64::NEG_INFINITY]).is_err());
    assert!(CostTable::from_minutes(2, 2, &[None]).is_err());
    assert!(CostTable::from_minutes(usize::MAX, 2, &[]).is_err());
    assert_eq!(CostTable::from_minutes(3, 0, &[]).unwrap().n_demand(), 3);
}

#[test]
fn proof_can_replace_the_greedy_sites_and_fails_explicitly_when_interrupted() {
    // The central site covers four. Two smaller catchments together cover all six.
    let costs = table(&[
        &[1, 1, 2],
        &[1, 1, 2],
        &[1, 2, 1],
        &[1, 2, 1],
        &[2, 1, 2],
        &[2, 2, 1],
    ]);
    let mut q = LocationParams {
        cutoff: 1.,
        n_facilities: 2,
        swap: false,
        ..Default::default()
    };
    let run = |p: &LocationParams| locate_facilities(&costs, &[1.; 6], p);
    let first = run(&q).unwrap();
    assert_eq!(
        (first.sites, first.covered, first.upper_bound),
        (vec![0, 1], 5., 6.)
    );
    q.exact_node_limit = Some(1);
    assert!(run(&q).unwrap_err().to_string().contains("node limit"));
    q.exact_node_limit = Some(100);
    let solved = run(&q).unwrap();
    assert_eq!(
        (solved.sites, solved.covered, solved.upper_bound),
        (vec![1, 2], 6., 6.)
    );
    assert_eq!(solved.objective_greedy, 5.);
    assert_eq!(
        solved.assigned_site,
        [Some(1), Some(1), Some(2), Some(2), Some(1), Some(2)]
    );
    assert!(solved.exact_nodes.unwrap() > 1);
    q.capacity = Some(vec![3.; 3]);
    assert!(run(&q).is_err());
    q.capacity = None;
    q.min_gain = 1.;
    assert!(run(&q).is_err());
    q.exact_node_limit = None;
    q.min_gain = 0.;
    q.swap = true;
    assert_eq!(run(&q).unwrap().covered, 6.);
    q.cancel.cancel();
    assert_eq!(run(&q).unwrap_err(), RouteError::Cancelled);
}

#[test]
fn every_small_coverage_proof_agrees_with_a_power_set() {
    // All 3 x 3 reachability matrices. Vary fixed sites, budgets and swaps.
    let weights = [0.25, 2.5, 1.];
    for mask in 0..512 {
        let times: Vec<Option<u32>> = (0..9)
            .map(|k| (mask & (1 << k) != 0).then_some(5))
            .collect();
        let costs = CostTable::from_minutes(3, 3, &times).unwrap();
        for fixed in [false, true] {
            for budget in 1..=2 {
                let q = LocationParams {
                    existing: if fixed { vec![1] } else { vec![] },
                    cutoff: 5.,
                    n_facilities: budget,
                    swap: mask % 2 == 0,
                    exact_node_limit: Some(32),
                    ..Default::default()
                };
                let actual = locate_facilities(&costs, &weights, &q).unwrap();
                let mut best = 0f64;
                for subset in 0u32..8 {
                    if subset.count_ones() as usize > budget {
                        continue;
                    }
                    let value = (0..3)
                        .filter(|&i| {
                            (0..3).any(|j| {
                                (fixed && j == 1 || subset & (1 << j) != 0)
                                    && times[i * 3 + j].is_some()
                            })
                        })
                        .map(|i| weights[i])
                        .sum();
                    best = best.max(value);
                }
                assert_eq!(
                    (actual.covered, actual.upper_bound),
                    (best, best),
                    "mask {mask}"
                );
                assert!(
                    actual.sites.len() <= budget
                        && actual.sites.iter().all(|j| !q.existing.contains(j))
                );
            }
        }
    }
}

#[test]
fn last_bit_is_a_valid_choice_and_existing_sites_do_not_use_bits() {
    let mut q = LocationParams {
        cutoff: 0.,
        exact_node_limit: Some(16),
        existing: vec![0],
        ..Default::default()
    };
    let mut costs = vec![None; 65];
    costs[64] = Some(0);
    let costs = CostTable::from_minutes(1, 65, &costs).unwrap();
    assert_eq!(locate_facilities(&costs, &[1.], &q).unwrap().sites, [64]);
    q.existing.clear();
    assert!(locate_facilities(&costs, &[1.], &q).is_err());
}

#[test]
fn capacity_conserves_demand_and_allows_several_units_at_a_site() {
    let t = table(&[&[0, 9], &[1, 1], &[9, 2]]);
    let p = LocationParams {
        existing: vec![0],
        n_facilities: 2,
        cutoff: 2.,
        capacity: Some(vec![4., 3.]),
        ..Default::default()
    };
    let s = locate_facilities(&t, &[2., 4., 5.], &p).unwrap();
    assert_eq!(s.sites, [1, 1]);
    assert_eq!(s.covered_before, 4.);
    assert_eq!(s.covered, 10.);
    assert_eq!(s.served, [2., 4., 4.]);
    assert_eq!(s.flows.iter().map(|f| f.2).sum::<f64>(), s.covered);
    assert!(s.upper_bound >= s.covered);
}

#[test]
fn partial_cover_and_travel_time_models_keep_isolated_demand_visible() {
    let t = CostTable::from_minutes(
        4,
        2,
        &[
            Some(0),
            Some(4),
            Some(1),
            Some(4),
            Some(10),
            Some(5),
            None,
            None,
        ],
    )
    .unwrap();
    let weights = [5., 2., 1., 2.];
    let mut q = LocationParams {
        model: LocationModel::SetCover,
        cutoff: 5.,
        coverage: 0.6,
        ..Default::default()
    };
    let partial = locate_facilities(&t, &weights, &q).unwrap();
    assert_eq!((partial.sites, partial.unservable), (vec![1], vec![3]));
    q.model = LocationModel::PMedian;
    let median = locate_facilities(&t, &weights, &q).unwrap();
    assert_eq!((median.sites, median.objective), (vec![0], 12.));
    assert_eq!(median.assigned_site[3], None);
    assert_eq!(median.unservable_demand, 2.);
    q.model = LocationModel::PCenter;
    let center = locate_facilities(&t, &weights, &q).unwrap();
    assert_eq!((center.sites, center.objective), (vec![1], 5.));
    q.unreachable_time = Some(6.);
    assert!(locate_facilities(&t, &weights, &q).is_err());
    q.unreachable_time = None;
    assert!(locate_facilities(&t, &[f64::MAX; 4], &q).is_err());
}

#[test]
fn catchment_preserves_reachable_supply_for_all_five_decay_models() {
    let a: Vec<_> = (0..36)
        .map(|k| if k % 3 == 2 { None } else { Some(k * 2) })
        .collect();
    let t = CostTable::from_minutes(12, 3, &a).unwrap();
    let f = CostTable::from_dense(
        12,
        3,
        &a.iter()
            .map(|x| x.map_or(f64::NAN, f64::from))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let demand: Vec<_> = (1..=12).map(f64::from).collect();
    let capacity = [100., 30., 2.];
    for decay in [
        DecayFunction::Step,
        DecayFunction::Exponential,
        DecayFunction::FixedExponential {
            decay_constant: 0.01,
        },
        DecayFunction::Linear { width_minutes: 8 },
        DecayFunction::Logistic {
            standard_deviation_minutes: 7.,
        },
    ] {
        let q = FloatingCatchmentParams {
            cutoff: 12.,
            decay,
            ..Default::default()
        };
        let r = floating_catchment(&t, &demand, &capacity, &q).unwrap();
        assert_eq!(r, floating_catchment(&f, &demand, &capacity, &q).unwrap());
        assert_eq!(r.unreached_supply, 2.);
        let shared: f64 = r.index.iter().zip(&demand).map(|(i, w)| i * w).sum();
        assert!((shared - 130.).abs() < 1e-10);
        if matches!(q.decay, DecayFunction::Step) {
            assert_eq!(r.catchment_demand, [6., 3., 0.]);
        }
        q.cancel.cancel();
        assert_eq!(
            floating_catchment(&t, &demand, &capacity, &q).unwrap_err(),
            RouteError::Cancelled
        );
    }
}

#[test]
fn priority_tiers_and_weights_precede_total_gain() {
    let groups = [
        BudgetGroup {
            marginal: &[7., 2.],
            covered: 1.,
            total: 10.,
        },
        BudgetGroup {
            marginal: &[4., 4.],
            covered: 0.,
            total: 8.,
        },
    ];
    assert_eq!(
        allocate_budget(&groups, 2, BudgetCriterion::Utilitarian)
            .unwrap()
            .group,
        [0, 1]
    );
    assert_eq!(
        allocate_budget(&groups, 2, BudgetCriterion::Maximin)
            .unwrap()
            .group,
        [1, 0]
    );
    let rules = BudgetRules {
        tiers: Some(&[1, 0]),
        eligible: Some(&[true, true]),
        weights: Some(&[2., 1.]),
    };
    assert_eq!(
        allocate_budget_with(&groups, 3, BudgetCriterion::Utilitarian, &rules)
            .unwrap()
            .group,
        [1, 1, 0]
    );
    let invalid = BudgetGroup {
        marginal: &[1., 2.],
        covered: 0.,
        total: 8.,
    };
    assert!(allocate_budget(&[invalid], 2, BudgetCriterion::Utilitarian).is_err());
}

#[test]
fn great_circle_search_handles_wraparound_zero_distance_and_poles() {
    let a = [(179.99, 0.), (0., 89.999)];
    let b = [(-179.99, 0.), (179.99, 0.), (180., 89.999)];
    let cancel = CancelToken::new();
    let result = distance_pairs(&a, &b, 2500., &cancel).unwrap();
    assert_eq!(result.from, [0, 0, 1]);
    assert_eq!(result.to, [0, 1, 2]);
    assert!(result.metres[0] > 2200. && result.metres[0] < 2250.);
    assert_eq!(result.metres[1], 0.);
    assert!(result.metres[2] < 250.);
    assert_eq!(distance_pairs(&a, &b, 0., &cancel).unwrap().to, [1]);
    cancel.cancel();
    assert_eq!(
        distance_pairs(&[], &[], 0., &cancel).unwrap_err(),
        RouteError::Cancelled
    );
}

#[test]
fn the_dateline_and_poles_have_unique_positions_for_zero_distance() {
    let a = [(-180., -8.), (-112., 90.), (159., -90.)];
    let b = [(180., -8.), (40., 90.), (-124., -90.)];
    let rows = distance_pairs(&a, &b, 0., &CancelToken::new()).unwrap();
    assert_eq!(rows.to, [0, 1, 2]);
    assert_eq!(rows.metres, [0.; 3]);
    assert!(distance_pairs(&[(181., 0.)], &b, 1., &CancelToken::new()).is_err());
}
