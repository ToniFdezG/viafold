//! Dense clocks under the detailed journey policy. No geometry or
//! percentile reduction. Each cell has explicit reachability and provenance.
use crate::{Coordinate, Engine, Limits, RoutePolicy, RouteRequest, TravelMode, location, search};
use serde::{Deserialize, Serialize};
use viafold_kernel::{CancelToken, JourneyTime, JourneyWindow, journey_times};

fn budget() -> usize {
    4096
}

/// An origin by destination matrix evaluated at several service seconds.
/// All times in a request denote departures or all denote arrival deadlines.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JourneyMatrixRequest {
    /// Transit or one street mode.
    #[serde(default)]
    pub mode: TravelMode,
    /// Date anchoring every clock, YYYYMMDD.
    pub date: u32,
    /// One to 64 service seconds. Order and duplicates are retained.
    pub at_s: Vec<u32>,
    /// Find the latest departure meeting each deadline.
    #[serde(default)]
    pub arrive_by: bool,
    /// Ordered WGS84 [longitude, latitude] departure points.
    pub origins: Vec<Coordinate>,
    /// Ordered WGS84 [longitude, latitude] arrival points.
    pub destinations: Vec<Coordinate>,
    /// The same event and street assumptions as a detailed route.
    #[serde(default)]
    pub policy: RoutePolicy,
    /// Permit and flag conditional or estimated events.
    #[serde(default)]
    pub allow_estimates: bool,
    /// Travel constraints and per-call concurrency.
    #[serde(default)]
    pub limits: Limits,
    /// Maximum result cells per batch across all clocks. Defaults to 4096.
    #[serde(default = "budget")]
    pub cell_budget: usize,
}

/// Compact counterpart of one route query. Durations use integer seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum JourneyCell {
    /// A feasible trip on the specified query clock.
    Found {
        /// Origin departure, including access time in the subsequent journey.
        departure_s: u32,
        /// Arrival after egress.
        arrival_s: u32,
        /// Door-to-door seconds, including any waiting.
        duration_s: u32,
        /// Seconds on foot, including access, transfers and egress.
        walking_s: u32,
        /// Vehicles boarded, excluding stay-seated changes.
        boardings: u32,
        /// The selected trip uses one or more qualified events.
        estimated: bool,
    },
    /// No feasible result under the requested travel and projection limits.
    Unreachable,
    /// Strict search failed and a search permitting estimates succeeded.
    EstimatesRequired,
}

impl From<JourneyTime> for JourneyCell {
    fn from(t: JourneyTime) -> Self {
        Self::Found {
            departure_s: t.departure_s as u32,
            arrival_s: t.arrival_s as u32,
            duration_s: (t.arrival_s - t.departure_s) as u32,
            walking_s: t.walking_s as u32,
            boardings: t.boardings,
            estimated: t.estimated,
        }
    }
}

/// One row, valid during the sink callback. Indices start at zero.
#[derive(Debug, Serialize)]
pub struct JourneyRow<'a> {
    /// Index into the request's origins.
    pub origin: usize,
    /// Index into the request's clocks.
    pub sample: usize,
    /// Requested second on the service clock.
    pub at_s: u32,
    /// True for a latest-departure search.
    pub arrive_by: bool,
    /// One answer per destination in input order.
    pub cells: &'a [JourneyCell],
}

impl JourneyMatrixRequest {
    fn dimensions(&self) -> Result<usize, String> {
        let rows = self.origins.len();
        let columns = self.destinations.len();
        if !(1..=4096).contains(&rows)
            || !(1..=4096).contains(&columns)
            || !(1..=64).contains(&self.at_s.len())
        {
            return Err("expected 1..4096 points per axis and 1..64 service clocks".into());
        }
        let width = columns * self.at_s.len();
        if !(width..=65536).contains(&self.cell_budget) || rows * width > 65536 {
            return Err("journey_matrix requires one origin across all clocks to fit cell_budget and at most 65536 cells per request".into());
        }
        Ok(width)
    }

    fn windows(&self) -> Result<Vec<JourneyWindow>, String> {
        self.at_s
            .iter()
            .map(|&at| {
                let (start_s, deadline_s) = search::window(at, self.arrive_by, &self.limits)?;
                Ok(JourneyWindow {
                    start_s,
                    deadline_s,
                    arrive_by: self.arrive_by,
                })
            })
            .collect()
    }

    fn reference(&self) -> RouteRequest {
        RouteRequest {
            mode: self.mode,
            date: self.date,
            at_s: self.at_s[0],
            arrive_by: self.arrive_by,
            origin: self.origins[0],
            destination: self.destinations[0],
            policy: self.policy.clone(),
            limits: self.limits.clone(),
            allow_estimates: self.allow_estimates,
        }
    }
}

type Point = (f64, f64);

impl Engine {
    /// Emit one row per origin and then per clock in input order. For
    /// arrival queries, report a latest departure on the same second grid
    /// as [route](Self::route). Stop on the first sink or search error.
    pub fn journey_matrix(
        &self,
        q: &JourneyMatrixRequest,
        emit: impl FnMut(JourneyRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.journey_matrix_with_cancel(q, &CancelToken::new(), emit)
    }

    /// As [journey_matrix](Self::journey_matrix), with cooperative
    /// cancellation during searches and between streamed rows. Discard
    /// incomplete output on error.
    pub fn journey_matrix_with_cancel(
        &self,
        q: &JourneyMatrixRequest,
        cancel: &CancelToken,
        mut emit: impl FnMut(JourneyRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let check = || {
            if cancel.is_cancelled() {
                Err("journey matrix cancelled".to_owned())
            } else {
                Ok(())
            }
        };
        check()?;
        let width = q.dimensions()?;
        q.mode.check(&q.limits)?;
        let windows = q.windows()?;
        let through = windows
            .iter()
            .map(|w| w.deadline_s)
            .max()
            .unwrap_or_default();
        let network = self.view(q.mode, q.date, &q.limits, through as u32)?;
        let (mut params, _) = search::parameters(&q.reference(), q.allow_estimates, 1)?;
        params.n_threads = q.limits.threads;
        params.cancel = cancel.clone();
        let points = |positions: &[Coordinate]| -> Result<Vec<Option<Point>>, String> {
            let v = positions
                .iter()
                .map(location)
                .collect::<Result<Vec<_>, _>>()?;
            let snaps = self.projections(&v, q.mode)?;
            Ok(v.into_iter()
                .zip(snaps)
                .map(|(point, snap)| {
                    snap.filter(|s| q.limits.max_snap_m.is_none_or(|max| s.gap_m <= max))
                        .map(|_| point)
                })
                .collect())
        };
        let origins = points(&q.origins)?;
        let destinations = points(&q.destinations)?;
        let columns = destinations.len();
        let chunk_size = q.cell_budget / width;
        let strict = q.mode == TravelMode::Transit && !q.allow_estimates;
        for (block, chunk) in origins.chunks(chunk_size).enumerate() {
            check()?;
            let mut cells = vec![JourneyCell::Unreachable; chunk.len() * width];
            let mut from = Vec::new();
            let mut to = Vec::new();
            let mut slots = Vec::new();
            for (j, &destination) in destinations.iter().enumerate() {
                let Some(d) = destination else { continue };
                for (i, &origin) in chunk.iter().enumerate() {
                    if let Some(o) = origin {
                        from.push(o);
                        to.push(d);
                        slots.push(i * width + j);
                    }
                }
            }
            if !slots.is_empty() {
                params.timing.allow_estimates = q.allow_estimates;
                let values = journey_times(&network, &from, &to, &windows, &params)
                    .map_err(|e| e.to_string())?;
                let mut missing = Vec::new();
                for (i, samples) in values.into_iter().enumerate() {
                    let mut incomplete = false;
                    for (k, t) in samples.into_iter().enumerate() {
                        if let Some(t) = t {
                            cells[slots[i] + k * columns] = t.into();
                        } else {
                            incomplete = true;
                        }
                    }
                    if strict && incomplete {
                        missing.push(i);
                    }
                }
                if !missing.is_empty() {
                    // A permissive pass can explain an empty strict cell.
                    // It may never replace an existing strict answer.
                    params.timing.allow_estimates = true;
                    let select = |v: &[Point]| missing.iter().map(|&i| v[i]).collect::<Vec<_>>();
                    let relaxed =
                        journey_times(&network, &select(&from), &select(&to), &windows, &params)
                            .map_err(|e| e.to_string())?;
                    for (i, samples) in missing.into_iter().zip(relaxed) {
                        for (k, t) in samples.into_iter().enumerate() {
                            let cell = &mut cells[slots[i] + k * columns];
                            if t.is_some() && *cell == JourneyCell::Unreachable {
                                *cell = JourneyCell::EstimatesRequired;
                            }
                        }
                    }
                }
            }
            for (i, answers) in cells.chunks_exact(width).enumerate() {
                let origin = block * chunk_size + i;
                for (sample, values) in answers.chunks_exact(columns).enumerate() {
                    check()?;
                    emit(JourneyRow {
                        origin,
                        sample,
                        at_s: q.at_s[sample],
                        arrive_by: q.arrive_by,
                        cells: values,
                    })?;
                }
            }
        }
        Ok(())
    }
}
