//! Conservation of fractional travel demand through a transfer.
use viafold::{AssignmentRequest, AssignmentRow, Engine, kernel};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graph = kernel::build_from_bytes(
        include_bytes!("../tests/fixtures/grid.osm.pbf"),
        &[("line.zip", include_bytes!("../tests/fixtures/fixture.zip"))],
        &Default::default(),
    )?;
    let request: AssignmentRequest = serde_json::from_str(include_str!("assignment.json"))?;
    let mut movements = Vec::new();
    let mut totals = None;
    Engine::new(graph)?.assign(&request, |r| {
        match r {
            AssignmentRow::Segment(s) => {
                println!("{}  {} to {}  {} passengers", s.route, s.from, s.to, s.load);
                movements.push(s.load);
            }
            AssignmentRow::Stop(s) if s.stop == "X" => {
                assert_eq!(
                    (s.first_boardings, s.transfers_in, s.alightings),
                    (4., 13., 14.25)
                );
            }
            AssignmentRow::Summary(summary) => totals = Some(summary),
            _ => {}
        }
        Ok(())
    })?;
    let totals = totals.ok_or("incomplete assignment")?;
    assert_eq!(movements, [14.25, 17.]);
    assert_eq!(totals.requested, 30.25);
    assert_eq!(totals.boardings, totals.transit + totals.transfers);
    assert_eq!(
        totals.requested,
        totals.direct + totals.transit + totals.unreachable + totals.estimates_required
    );
    println!(
        "{} riders on transit, {} boardings, {} transfers",
        totals.transit, totals.boardings, totals.transfers
    );
    Ok(())
}
