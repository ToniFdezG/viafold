//! Keep only selected ride labels. Every deadline probe owns its result
//! before the next search recycles the arena, including failed probes.
use super::{
    batch, dispatch_clocks, Arrival, Capture, JourneyOutcome, JourneyTime, JourneyWindow, Network,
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
        batch::Windows::Individual(windows),
        params,
        |mut rows: Vec<JourneyTrace>| rows.pop().expect("one result for the selected window"),
    )
}

/// Query a single pair at several departure times or arrival deadlines.
/// The order and cardinality match `windows`, including repeated clocks,
/// unreachable trips and refusals under a strict event policy. The search
/// reuses the endpoint walks and bounds, without storing leg geometry.
/// The input, cancellation and time limits are those of
/// [journey_times](super::journey_times). Bound the number of windows and
/// account for each linked trip in the returned traces.
pub fn journey_series(
    network: &Network,
    origin: Point,
    destination: Point,
    windows: &[JourneyWindow],
    params: &TripOptionsParams,
) -> Result<Vec<JourneyTrace>, RouteError> {
    let mut result = dispatch_clocks(
        network,
        &[origin],
        &[destination],
        batch::Windows::Shared(windows),
        params,
        std::convert::identity,
    )?;
    Ok(result.pop().expect("one series for one pair"))
}

impl JourneyTrace {
    /// Check the exact selected vehicles and stop positions against a
    /// reconstruction on this same network and service-day view. Includes
    /// the boarding and alighting clocks, expected waits and continuations.
    /// This does not inspect geometry or reclassify the source evidence.
    pub fn matches_itinerary(&self, itinerary: &crate::Itinerary) -> bool {
        let JourneyOutcome::Found(t) = self.outcome else {
            return false;
        };
        let mut clock = i64::from(itinerary.departure_s);
        if itinerary.departure_s != t.departure_s
            || clock + i64::from(itinerary.total_duration_s) != i64::from(t.arrival_s)
        {
            return false;
        }
        let mut rides = self.rides.iter();
        for leg in &itinerary.legs {
            let from = clock + i64::from(leg.wait_s);
            clock = from + i64::from(leg.duration_s);
            let Some(pattern) = leg.pattern else {
                continue;
            };
            let Some(r) = rides.next() else {
                return false;
            };
            if pattern != r.pattern
                || leg.selected_trip != Some(r.trip as usize)
                || leg.board_stop_sequence.and_then(|n| n.checked_sub(1)) != Some(r.board_pos)
                || leg.alight_stop_sequence.and_then(|n| n.checked_sub(1)) != Some(r.alight_pos)
                || leg.expected_wait != r.expected
                || leg.stay_seated != r.stay_seated
                || from != i64::from(r.board_s)
                || clock != i64::from(r.alight_s)
            {
                return false;
            }
        }
        clock == i64::from(t.arrival_s) && rides.next().is_none()
    }
}
