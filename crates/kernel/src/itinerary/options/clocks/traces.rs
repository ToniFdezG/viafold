//! Keep only selected ride labels. Every deadline probe owns its result
//! before the next search recycles the arena, including failed probes.
use super::{
    clocks, dispatch_clocks, Arrival, Capture, JourneyOutcome, JourneyTime, JourneyWindow, Network,
    Point, RouteError, Search, Step, TripOptionsParams, NONE,
};

/// One section of a journey on a single GTFS trip. Stop positions are
/// zero based on this pattern, even when the stop ID occurs more than once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JourneyRide {
    /// Index in the queried timetable. Rebuilding or changing the date
    /// window may change indices.
    pub pattern: u32,
    /// Schedule index within the pattern, scoped to the same network.
    pub trip: u32,
    /// First occupied position, inclusive.
    pub board_pos: u32,
    /// Last stop of this ride. The departing segment here is excluded.
    pub alight_pos: u32,
    /// Departure on the request clock, in seconds.
    pub board_s: i32,
    /// Arrival on the request clock, in seconds.
    pub alight_s: i32,
    /// No new boarding at this trip boundary.
    pub stay_seated: bool,
    /// A headway-based expected wait supplied the departure. No specific
    /// vehicle instance can be inferred from this clock.
    pub expected: bool,
}

/// A time query and its chosen rides, with no route geometry or street steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JourneyTrace {
    /// Same clock, event qualifications and failure status as journey_times.
    pub outcome: JourneyOutcome,
    /// In travel order. Empty on direct trips and unsuccessful queries.
    pub rides: Vec<JourneyRide>,
}

impl Capture for JourneyTrace {
    fn empty(outcome: JourneyOutcome) -> Self {
        Self {
            outcome,
            rides: Vec::new(),
        }
    }

    fn selected(time: JourneyTime, search: &Search, arrival: Arrival) -> Self {
        let mut rides = Vec::with_capacity(arrival.rides as usize);
        let mut i = arrival.label;
        while i != NONE {
            let label = search.arena[i as usize];
            if let Step::Ride {
                pattern,
                trip,
                board_pos,
                alight_pos,
                board_time,
                expected,
            } = label.step
            {
                rides.push(JourneyRide {
                    pattern,
                    trip,
                    board_pos,
                    alight_pos,
                    board_s: board_time,
                    alight_s: label.time,
                    stay_seated: label.stay_seated(&search.arena),
                    expected,
                });
            }
            i = label.back;
        }
        rides.reverse();
        Self {
            outcome: JourneyOutcome::Found(time),
            rides,
        }
    }
}

/// Search sparse ordered pairs with one window per pair. Coordinates
/// use (latitude, longitude). Pair `i` uses `origins[i]`, `destinations[i]`
/// and `windows[i]`, in order. The caller bounds batch size. Each query
/// has the same eligibility, deadline and strict event rules as
/// [journey_times](super::journey_times). Invalid dimensions, unsupported
/// fare constraints and cancellation fail the entire batch.
pub fn journey_traces(
    network: &Network,
    origins: &[Point],
    destinations: &[Point],
    windows: &[JourneyWindow],
    params: &TripOptionsParams,
) -> Result<Vec<JourneyTrace>, RouteError> {
    if windows.len() != origins.len() {
        return Err(RouteError::Invalid(
            "expected one journey window per pair".into(),
        ));
    }
    dispatch_clocks(
        network,
        origins,
        destinations,
        windows,
        params,
        |sh, i, o, d, worker| {
            let mut rows = clocks(sh, o, d, std::slice::from_ref(&windows[i]), worker)?;
            Ok(rows.pop().expect("one result for the selected window"))
        },
    )
}
