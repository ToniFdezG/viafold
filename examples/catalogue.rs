//! Find lines at a stop and inspect a matching dated vehicle.
use viafold::kernel::build_from_bytes;
use viafold::{Engine, RoutesRequest, StopsRequest, TimetableRequest};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graph = build_from_bytes(
        include_bytes!("../tests/fixtures/grid.osm.pbf"),
        &[(
            "fixture.zip",
            include_bytes!("../tests/fixtures/fixture.zip"),
        )],
        &Default::default(),
    )?;
    let net = Engine::new(graph)?;
    let date = 20260715;
    let locations = net.stops(&StopsRequest {
        text: Some("transfer".into()),
        date: Some(date),
        ..Default::default()
    })?;
    let stop = locations
        .stops
        .first()
        .ok_or("expected the demo transfer")?;
    let mut query = RoutesRequest {
        feed: Some(stop.feed.into()),
        stop: Some(stop.id.into()),
        date: Some(date),
        max_results: Some(1),
        ..Default::default()
    };
    loop {
        let page = net.routes(&query)?;
        for line in page.routes {
            let Some(trip) = line.example_trip else {
                continue;
            };
            let schedule = net
                .timetable(&TimetableRequest {
                    feed: line.feed.into(),
                    date,
                    trip: trip.into(),
                    interpolation: Default::default(),
                })?
                .ok_or("missing trip")?;
            assert_eq!(schedule.route, line.id);
            println!("{} {} {} {}", stop.feed, stop.id, line.id, trip);
        }
        let Some(next) = page.next else { break };
        query.after = Some(next);
    }
    Ok(())
}
