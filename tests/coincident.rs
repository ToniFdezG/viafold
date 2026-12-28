//! A valid zero-length journey traverses no street or projection connector.
use viafold::{
    AssignmentRequest, AssignmentRow, Coordinate, Demand, Engine, JourneyCell,
    JourneyMatrixRequest, Leg, RouteRequest, TravelMode, kernel as k,
};

fn network() -> Engine {
    let g = k::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("line.zip", include_bytes!("fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap();
    Engine::new(k::Network::from_bytes(&g.to_bytes()).unwrap()).unwrap()
}

fn request() -> RouteRequest {
    serde_json::from_str(
        r#"{
        "origin":[-77.049,38.9005],"destination":[-77.049,38.9005],
        "date":20260715,"at_s":30601,
        "limits":{"walk_minutes":3,"trip_minutes":60}
    }"#,
    )
    .unwrap()
}

fn query(q: &RouteRequest) -> JourneyMatrixRequest {
    JourneyMatrixRequest {
        origins: vec![q.origin],
        destinations: vec![q.destination],
        at_s: vec![q.at_s],
        date: q.date,
        mode: q.mode,
        arrive_by: q.arrive_by,
        policy: q.policy.clone(),
        limits: q.limits.clone(),
        allow_estimates: false,
        cell_budget: 1,
    }
}
fn clock(net: &Engine, q: &RouteRequest) -> JourneyCell {
    let mut result = None;
    net.journey_matrix(&query(q), |row| {
        result = Some(row.cells[0]);
        Ok(())
    })
    .unwrap();
    result.unwrap()
}

#[test]
fn identical_points_never_charge_a_return_walk_to_the_street() {
    let net = network();
    let mut q = request();
    for mode in [
        TravelMode::Transit,
        TravelMode::Walk,
        TravelMode::Drive,
        TravelMode::Bike,
    ] {
        q.mode = mode;
        for back in [false, true] {
            q.arrive_by = back;
            for crossings in [false, true] {
                if crossings && matches!(mode, TravelMode::Drive | TravelMode::Bike) {
                    continue;
                }
                q.policy.walk_intersections = crossings;
                let candidate = net.route(&q).unwrap().unwrap();
                assert!(candidate.snaps.iter().all(|s| s.gap_m > 20.));
                assert_eq!(
                    (candidate.departure_s, candidate.arrival_s),
                    (q.at_s, q.at_s)
                );
                assert_eq!(candidate.journey.duration_seconds, 0);
                assert!(candidate.omitted_walk_shapes.is_empty());
                assert_eq!(candidate.journey.legs.len(), 1);
                match &candidate.journey.legs[0] {
                    Leg::Walk(l) | Leg::Bike(l) | Leg::Drive(l) => {
                        assert_eq!(l.from.coordinate, Some(q.origin));
                        assert_eq!(l.to.coordinate, Some(q.destination));
                        assert_eq!(l.distance_meters, Some(0));
                        assert!(
                            l.geometry.is_none()
                                && l.endpoint_connector.is_none()
                                && l.station_steps.is_empty()
                        );
                    }
                    Leg::Transit(_) => panic!("unexpected boarding"),
                }
                assert!(
                    matches!(clock(&net,&q),JourneyCell::Found{departure_s,arrival_s,duration_s:0,walking_s:0,boardings:0,estimated:false}
                if departure_s==q.at_s&&arrival_s==q.at_s)
                );
                assert_eq!(net.plan(&q, 3).unwrap()[0].arrival_s, q.at_s);
            }
        }
    }
}

#[test]
fn coincident_points_still_require_valid_projections_and_service_clocks() {
    let net = network();
    let mut q = request();
    q.policy.direct_walk_s = Some(0);
    assert_eq!(net.route(&q).unwrap().unwrap().arrival_s, q.at_s);
    let load = AssignmentRequest {
        query: query(&q),
        demand: vec![Demand {
            origin: 0,
            destination: 0,
            sample: 0,
            passengers: 9.5,
        }],
        by_pair: false,
        by_trip: true,
        capacity: None,
    };
    net.assign(&load, |r| {
        assert!(matches!(r,AssignmentRow::Summary(s) if s.direct==9.5 && s.boardings==0.));
        Ok(())
    })
    .unwrap();
    q.limits.max_snap_m = Some(1.);
    assert!(net.route(&q).unwrap().is_none());
    assert_eq!(clock(&net, &q), JourneyCell::Unreachable);
    q.limits.max_snap_m = None;
    q.origin = Coordinate::new(0., 0.);
    q.destination = q.origin;
    assert!(net.route(&q).unwrap().is_none());
    assert_eq!(clock(&net, &q), JourneyCell::Unreachable);
    q.origin = Coordinate::new(0., 92.);
    q.destination = q.origin;
    assert!(net.route(&q).is_err());
    let mut q = request();
    q.at_s = 86_400;
    assert!(net.route(&q).is_err());
}

#[test]
fn distinct_points_on_the_same_projection_keep_both_connectors() {
    let net = network();
    let mut q = request();
    q.destination = Coordinate::new(-77.049, 38.9004);
    let trip = net.route(&q).unwrap().unwrap();
    assert_eq!(trip.snaps[0].street, trip.snaps[1].street);
    let duration = trip.arrival_s - trip.departure_s;
    assert!(duration > 0);
    q.policy.direct_walk_s = Some(duration - 1);
    assert!(net.route(&q).unwrap().is_none());
    assert_eq!(clock(&net, &q), JourneyCell::Unreachable);
    q.policy.direct_walk_s = Some(duration);
    assert_eq!(net.route(&q).unwrap().unwrap().arrival_s, q.at_s + duration);
}
