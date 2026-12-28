//! A day with a cross-line block, an overlap and two nearby terminals.
use viafold::kernel::{self as k, SupplyParams, VehiclesParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graph = k::build_from_bytes(
        include_bytes!("../tests/fixtures/grid.osm.pbf"),
        &[(
            "operator.zip",
            include_bytes!("../tests/fixtures/fleet.zip"),
        )],
        &Default::default(),
    )?;
    let date = 20260715;
    let service = k::transit_supply(&graph, date, &SupplyParams::default())?;
    let outbound = service
        .rows
        .iter()
        .find(|r| r.route == "R1" && r.direction == Some(0))
        .unwrap();
    assert_eq!(outbound.mean_headway_s, Some(990.));
    assert_eq!(outbound.max_headway_s, Some(1680));
    assert_eq!(outbound.vehicles, Some(3));

    for (turn, radius, vehicles, idle) in [(60, 0., 4, 360), (60, 35., 3, 420), (61, 35., 5, 300)] {
        let mut policy = VehiclesParams::default();
        policy.layover_s = turn;
        policy.terminal_radius_m = radius;
        let mut assignments = Vec::new();
        let report = k::transit_vehicles(&graph, date, &policy, |r| {
            assignments.push((r.trip, r.vehicle));
            Ok(())
        })?;
        let total = report.rows.last().unwrap();
        assert_eq!(
            (total.trips, total.running_s, total.peak, total.conflicts),
            (6, 4320, 2, 1)
        );
        assert_eq!((total.vehicles, total.idle_s), (vehicles, idle));
        println!("{turn} s, {radius} m, {vehicles} vehicles, {idle} s idle");
        if vehicles == 3 {
            assert_eq!(
                assignments,
                [
                    ("T1", 1),
                    ("T3", 2),
                    ("T2", 1),
                    ("T4", 3),
                    ("T5", 3),
                    ("T6", 3)
                ]
            );
            println!("{assignments:?}");
        }
    }
    Ok(())
}
