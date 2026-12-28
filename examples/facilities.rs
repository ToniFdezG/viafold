//! Six neighborhoods, three candidate clinics and a ten-minute standard.
use viafold::kernel::{self, CostTable, FloatingCatchmentParams, LocationParams};

fn main() -> Result<(), kernel::RouteError> {
    let minutes = [
        [6., 8., 14.],
        [4., 7., 13.],
        [5., 12., 8.],
        [9., 16., 9.],
        [13., 10., 17.],
        [14., 18., 10.],
    ];
    let costs = CostTable::from_dense(6, 3, minutes.as_flattened())?;
    let residents = [100.; 6];
    let mut study = LocationParams::default();
    study.cutoff = 10.;
    study.n_facilities = 2;
    study.swap = false;
    study.exact_node_limit = Some(100);
    let result = kernel::locate_facilities(&costs, &residents, &study)?;
    assert_eq!(result.objective_greedy, 500.);
    assert_eq!(result.sites, [1, 2]);
    assert_eq!(result.covered, 600.);
    assert_eq!(result.covered, result.upper_bound);
    let mut catchment = FloatingCatchmentParams::default();
    catchment.cutoff = study.cutoff;
    let supply = [0., 30., 60.];
    let access = kernel::floating_catchment(&costs, &residents, &supply, &catchment)?;
    assert_eq!(access.index, [0.1, 0.1, 0.2, 0.2, 0.1, 0.2]);
    println!(
        "Open sites {:?} to cover {} residents.",
        result.sites, result.covered
    );
    println!("Appointments per resident: {:?}", access.index);
    Ok(())
}
