//! Sample exact service clocks for a pair. Keep the chosen vehicle
//! sequence for each sample, then reconstruct only the returned choices.
use crate::kernel::{JourneyOutcome, JourneyRide, JourneyTrace, JourneyWindow, journey_series};
use crate::{CancelToken, Candidate, Engine, RouteRequest, checkpoint, search};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_SAMPLES: u32 = 256;
const MAX_RESULTS: usize = 16;

/// A sampled interval of departures or arrival deadlines for one pair.
/// The first sample is `query.at_s`. An unaligned end adds no sample.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JourneyWindowRequest {
    /// Locations, service date, first clock, direction and travel policy.
    pub query: RouteRequest,
    /// Inclusive upper limit on the same service clock, in seconds.
    pub through_s: u32,
    /// Positive separation between consecutive samples, in seconds.
    pub step_s: u32,
    /// Maximum number of distinct itineraries to reconstruct, from 1 to 16.
    pub max_results: usize,
}

/// Outcome of a single sampled second. The one-based rank can exceed
/// the result limit. Such an itinerary is counted but omitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WindowSample {
    /// The sample selected this journey among the distinct winners.
    Found {
        /// One-based position in the complete ordering before truncation.
        rank: usize,
    },
    /// No feasible journey, even with estimated events.
    Unreachable,
    /// Only estimated or conditional journeys were feasible.
    EstimatesRequired,
}

/// One representative of a sequence of vehicle occurrences and stops.
#[derive(Debug, Serialize)]
pub struct WindowChoice {
    /// Sampled departure or deadline that produced this itinerary, in seconds.
    pub at_s: u32,
    /// Reconstructed path, clocks and evidence under the same policy.
    pub candidate: Candidate,
}

/// Distinct winners on a discrete grid of service seconds. This does
/// not enumerate departures between samples or slower tradeoffs.
#[derive(Debug, Serialize)]
pub struct JourneyWindowResult {
    /// First sampled service second.
    pub from_s: u32,
    /// Requested inclusive end of the grid.
    pub through_s: u32,
    /// Distance between consecutive samples, in seconds.
    pub step_s: u32,
    /// True if the samples are arrival deadlines.
    pub arrive_by: bool,
    /// Limit requested by the caller.
    pub max_results: usize,
    /// Sample outcomes in ascending clock order, including all misses.
    pub samples: Vec<WindowSample>,
    /// Count of distinct winners across all samples.
    pub distinct: usize,
    /// True if at least one winning sequence was omitted by the result limit.
    pub truncated: bool,
    /// Representatives in rank order, best first for the requested direction.
    pub choices: Vec<WindowChoice>,
}

impl JourneyWindowRequest {
    fn windows(&self) -> Result<Vec<JourneyWindow>, String> {
        if self.step_s == 0
            || self.through_s < self.query.at_s
            || !(1..=MAX_RESULTS).contains(&self.max_results)
        {
            return Err(
                "require a positive step_s, through_s >= at_s and max_results in 1..16".into(),
            );
        }
        let q = &self.query;
        // Check the requested endpoint even when the last step misses it.
        search::window(self.through_s, q.arrive_by, &q.limits)?;
        let last = (self.through_s - q.at_s) / self.step_s;
        if last >= MAX_SAMPLES {
            return Err("journey window exceeds 256 samples".into());
        }
        (0..=last)
            .map(|i| {
                let (start_s, deadline_s) =
                    search::window(q.at_s + i * self.step_s, q.arrive_by, &q.limits)?;
                Ok(JourneyWindow {
                    start_s,
                    deadline_s,
                    arrive_by: q.arrive_by,
                })
            })
            .collect()
    }
}

// Scheduled departures distinguish exact runs of a frequency template.
// An expected wait cannot identify a run. Repeated estimates on the
// same template and at the same stop positions form one choice.
fn service(ride: &JourneyRide) -> (u32, u32, u32, u32, bool, Option<i32>) {
    (
        ride.pattern,
        ride.trip,
        ride.board_pos,
        ride.alight_pos,
        ride.stay_seated,
        (!ride.expected).then_some(ride.board_s),
    )
}

impl JourneyWindowResult {
    fn new(q: &JourneyWindowRequest, n: usize) -> Self {
        Self {
            from_s: q.query.at_s,
            through_s: q.through_s,
            step_s: q.step_s,
            arrive_by: q.query.arrive_by,
            max_results: q.max_results,
            samples: vec![WindowSample::Unreachable; n],
            distinct: 0,
            truncated: false,
            choices: Vec::new(),
        }
    }

    /// The best sample for a service ranks first. Earliest arrival
    /// breaks a latest-departure tie and vice versa. A direct path
    /// has an empty sequence and contributes at most one result.
    fn select(&mut self, traces: &[JourneyTrace]) -> Vec<usize> {
        let mut found = Vec::new();
        for (i, t) in traces.iter().enumerate() {
            match t.outcome {
                JourneyOutcome::Found(time) => found.push((i, time)),
                JourneyOutcome::EstimatesRequired => {
                    self.samples[i] = WindowSample::EstimatesRequired
                }
                JourneyOutcome::Unreachable => {}
            }
        }
        found.sort_unstable_by_key(|&(i, t)| {
            let clocks = if self.arrive_by {
                (-t.departure_s, t.arrival_s)
            } else {
                (t.arrival_s, -t.departure_s)
            };
            (clocks, t.boardings, t.walking_s, i)
        });
        let mut selected = Vec::new();
        let mut seen = BTreeMap::new();
        for (i, _) in found {
            let key = traces[i].rides.iter().map(service).collect::<Vec<_>>();
            let rank = *seen.entry(key).or_insert_with(|| {
                self.distinct += 1;
                if self.distinct <= self.max_results {
                    selected.push(i);
                }
                self.distinct
            });
            self.samples[i] = WindowSample::Found { rank };
        }
        self.truncated = self.distinct > self.max_results;
        selected
    }
}

impl Engine {
    /// Sample the fastest journey at each clock, preserving estimate
    /// status. Return at most 16 distinct representatives from at most
    /// 256 samples. Invalid clocks, resource limits or an inconsistent
    /// reconstruction fail the request.
    pub fn journey_window(
        &self,
        request: &JourneyWindowRequest,
    ) -> Result<JourneyWindowResult, String> {
        self.journey_window_with_cancel(request, &CancelToken::new())
    }

    /// As [journey_window](Self::journey_window), with cancellation for
    /// both the timetable search and the selected reconstructions.
    pub fn journey_window_with_cancel(
        &self,
        request: &JourneyWindowRequest,
        cancel: &CancelToken,
    ) -> Result<JourneyWindowResult, String> {
        checkpoint(cancel)?;
        let windows = request.windows()?;
        let mut result = JourneyWindowResult::new(request, windows.len());
        let q = &request.query;
        let through = windows.last().expect("at least one sample").deadline_s;
        let Some(pair) = self.prepare_pair(q, through as u32, cancel)? else {
            return Ok(result);
        };
        let (mut params, _) = search::parameters(q, q.allow_estimates, 1)?;
        params.routes = pair.view.routes.clone();
        params.cancel = cancel.clone();
        let traces = journey_series(&pair.view, pair.origin, pair.destination, &windows, &params)
            .map_err(|e| e.to_string())?;
        checkpoint(cancel)?;
        let selected = result.select(&traces);
        let mut sample = q.clone();
        for index in selected {
            checkpoint(cancel)?;
            sample.at_s = q.at_s + request.step_s * index as u32;
            let trace = &traces[index];
            let JourneyOutcome::Found(t) = trace.outcome else {
                unreachable!("only successful clocks are selected")
            };
            let it = search::replay(&pair, &sample, t.departure_s, cancel)?;
            if !trace.matches_itinerary(&it) {
                return Err("journey window could not reproduce a selected route".into());
            }
            let candidate = self.candidate(&sample, it, pair.snaps, &pair.view)?;
            if candidate.estimated != t.estimated
                || candidate.journey.boardings != t.boardings
                || candidate.journey.walking_seconds != Some(i64::from(t.walking_s))
            {
                return Err(
                    "journey window timing or evidence changed during reconstruction".into(),
                );
            }
            result.choices.push(WindowChoice {
                at_s: sample.at_s,
                candidate,
            });
        }
        checkpoint(cancel)?;
        Ok(result)
    }
}
