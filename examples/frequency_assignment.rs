//! Reproduce the first-arrival example from the assignment guide.
use viafold::{
    Engine, FrequencyAssignmentRequest, FrequencyAssignmentRow, FrequencyJourney, kernel,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graph = kernel::build_from_bytes(
        include_bytes!("../tests/fixtures/grid.osm.pbf"),
        &[(
            "line.zip",
            include_bytes!("../tests/fixtures/frequency_assignment.zip"),
        )],
        &Default::default(),
    )?;
    let request: FrequencyAssignmentRequest =
        serde_json::from_str(include_str!("frequency-assignment.json"))?;
    let engine = Engine::new(graph)?;
    let mut segments = Vec::new();
    let mut summary = None;
    engine.assign_frequency(&request, |row| {
        match row {
            FrequencyAssignmentRow::Pair(p) => {
                let FrequencyJourney::Found {
                    total_s,
                    waiting_s,
                    riding_s,
                    estimated,
                    ..
                } = p.journey
                else {
                    return Err("unreachable example".into());
                };
                assert!(estimated);
                assert_eq!((waiting_s, riding_s, total_s), (550., 1540., 2092.));
                println!("Mean trip {total_s} s, including {waiting_s} s of waiting");
            }
            FrequencyAssignmentRow::Segment(s) => {
                println!("{}  {} to {}  {} riders", s.route, s.from, s.to, s.load);
                segments.push(s.load);
            }
            FrequencyAssignmentRow::Summary(s) => summary = Some(s),
            _ => {}
        }
        Ok(())
    })?;
    segments.sort_by(f64::total_cmp);
    assert_eq!(segments, [4., 8., 8., 12.]);
    let s = summary.ok_or("incomplete assignment")?;
    assert_eq!(
        (s.requested, s.estimated, s.boardings, s.transfers),
        (12., 12., 24., 12.)
    );
    Ok(())
}
