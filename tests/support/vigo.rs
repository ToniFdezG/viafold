//! Independent schedule oracle, only linked by integration tests.
//!
//! The two rows below transcribe the weekday service in VIGO's frozen
//! `test/fixtures/format-0.5.0/fixture.zip`. On 2026-07-15 local time, T1
//! runs from A to X and T2 leaves the same stop five minutes later for B.
//! There are no walking edges, frequency trips or extra boarding margins.

use vigo_route::timetable::{TimetableKernel, TimetableKernelInput, TimetableMatrixQueryInput};

const A: u32 = 0;
const X: u32 = 1;
const B: u32 = 2;
const EIGHT: u32 = 8 * 3600;

fn weekday_service() -> TimetableKernel {
    TimetableKernel::new(TimetableKernelInput {
        stop_count: 3,
        run_count: 2,
        departure_seconds: vec![EIGHT, EIGHT + 15 * 60].into(),
        arrival_seconds: vec![EIGHT + 10 * 60, EIGHT + 30 * 60].into(),
        from_stop: vec![A, X].into(),
        to_stop: vec![X, B].into(),
        sequence: vec![1, 1].into(),
        segment_trip: vec![0, 1].into(),
        segment_run: vec![0, 1].into(),
        continuity_break: vec![1, 1].into(),
        can_board: vec![1, 1].into(),
        can_alight: vec![1, 1].into(),
        trip_start: vec![0, 1, 2].into(),
        departure_offset: vec![0, 1, 2, 2].into(),
        departure_order: vec![0, 1].into(),
        transfer_offset: vec![0; 4].into(),
        transfer_to: Default::default(),
        transfer_duration: Default::default(),
        forbidden_same_stop: vec![0; 3].into(),
        same_stop_transfer_minimum: None,
        minimum_transfer_buffer_seconds: Some(0),
    })
    .expect("valid weekday timetable")
}

/// Return first boarding and final alighting in local seconds since midnight.
/// The time bound is inclusive. A missing journey means no feasible transfer.
pub fn reference(arrive_by: bool, at_s: u32) -> Option<(u32, u32)> {
    let at = f64::from(at_s);
    let result = weekday_service()
        .route_matrix_csa(TimetableMatrixQueryInput {
            origin_offsets: vec![0, 1],
            origin_stops: vec![A],
            origin_walk_seconds: vec![0.0],
            allow_pre_ride_transfers: vec![false],
            destination_offsets: vec![0, 1],
            destination_stops: vec![B],
            destination_walk_seconds: vec![0.0],
            allow_post_ride_transfers: Some(vec![false]),
            departure: if arrive_by { 0.0 } else { at },
            horizon: if arrive_by { at } else { at + 86_400.0 },
            arrive_by,
            maximum_boardings: Some(2),
            include_journeys: Some(true),
        })
        .expect("valid one-cell CSA query");

    let journeys = result.journeys.expect("requested journey witnesses");
    let journey = journeys[0].as_ref()?;
    // In a forward search the journey clock includes the initial wait.
    // Compare the vehicle clocks, independent of how each engine handles it.
    let mut rides = journey.legs.iter().filter(|leg| leg.kind == "ride");
    let first = rides.next().expect("A to X");
    let last = rides.next().expect("X to B");
    assert!(rides.next().is_none());
    assert_eq!((first.from_stop, first.to_stop), (Some(A), Some(X)));
    assert_eq!((last.from_stop, last.to_stop), (Some(X), Some(B)));
    assert!(first.arrival <= last.departure);
    Some((first.departure as u32, last.arrival as u32))
}

#[test]
fn schedule_bounds_are_inclusive_to_the_second() {
    let arrival = EIGHT + 30 * 60;
    let service = Some((EIGHT, arrival));
    assert_eq!(reference(false, EIGHT), service);
    assert_eq!(reference(false, EIGHT + 1), None);
    assert_eq!(reference(true, arrival), service);
    assert_eq!(reference(true, arrival - 1), None);
}
