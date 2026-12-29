//! Dense clocks under the detailed journey policy. No geometry or
//! percentile reduction. Each cell has explicit reachability and provenance.
use crate::{Coordinate, Engine, Limits, RoutePolicy, RouteRequest, TravelMode, location, search};
use serde::{Deserialize, Serialize};
pub use viafold_kernel::JourneyDuration;
use viafold_kernel::{
    CancelToken, JourneyOutcome, JourneyWindow, journey_durations, journey_times,
};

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

impl From<JourneyOutcome> for JourneyCell {
    fn from(outcome: JourneyOutcome) -> Self {
        match outcome {
            JourneyOutcome::Unreachable => Self::Unreachable,
            JourneyOutcome::EstimatesRequired => Self::EstimatesRequired,
            JourneyOutcome::Found(t) => Self::Found {
                departure_s: t.departure_s as u32,
                arrival_s: t.arrival_s as u32,
                duration_s: (t.arrival_s - t.departure_s) as u32,
                walking_s: t.walking_s as u32,
                boardings: t.boardings,
                estimated: t.estimated,
            },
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

/// One duration per destination, valid during the sink callback.
///
/// JSON emits a nullable `duration_s` array and two lists of zero-based
/// destination indices. `estimated` qualifies a time. `estimates_required`
/// qualifies a null. Other nulls indicate unreachable destinations.
#[derive(Debug)]
pub struct DurationRow<'a> {
    /// Index into the request's origins.
    pub origin: usize,
    /// Index into the request's clocks.
    pub sample: usize,
    /// Requested second on the service clock.
    pub at_s: u32,
    /// True for a latest-departure search.
    pub arrive_by: bool,
    /// One tagged duration per destination in input order.
    pub cells: &'a [JourneyDuration],
}

impl Serialize for DurationRow<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        // Stream each array from the borrowed row without another result buffer.
        struct Series<I>(I);
        impl<I: Iterator + Clone> Serialize for Series<I>
        where
            I::Item: Serialize,
        {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_seq(self.0.clone())
            }
        }
        let seconds = self.cells.iter().map(|cell| match cell {
            JourneyDuration::Found { duration_s, .. } => Some(*duration_s),
            _ => None,
        });
        let estimated = self.cells.iter().enumerate().filter_map(|(i, cell)| {
            matches!(
                cell,
                JourneyDuration::Found {
                    estimated: true,
                    ..
                }
            )
            .then_some(i)
        });
        let required = self
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, cell)| (*cell == JourneyDuration::EstimatesRequired).then_some(i));
        let mut row = serializer.serialize_struct("DurationRow", 7)?;
        row.serialize_field("origin", &self.origin)?;
        row.serialize_field("sample", &self.sample)?;
        row.serialize_field("at_s", &self.at_s)?;
        row.serialize_field("arrive_by", &self.arrive_by)?;
        row.serialize_field("duration_s", &Series(seconds))?;
        row.serialize_field("estimated", &Series(estimated))?;
        row.serialize_field("estimates_required", &Series(required))?;
        row.end()
    }
}

impl JourneyMatrixRequest {
    pub(crate) fn check_axes(&self) -> Result<(), String> {
        let rows = self.origins.len();
        let columns = self.destinations.len();
        if !(1..=4096).contains(&rows)
            || !(1..=4096).contains(&columns)
            || !(1..=64).contains(&self.at_s.len())
        {
            return Err("expected 1..4096 points per axis and 1..64 service clocks".into());
        }
        Ok(())
    }

    fn dimensions(&self) -> Result<usize, String> {
        self.check_axes()?;
        let rows = self.origins.len();
        let width = self.destinations.len() * self.at_s.len();
        if !(width..=65536).contains(&self.cell_budget) || rows * width > 65536 {
            return Err("journey matrices require one origin across all clocks to fit cell_budget and at most 65536 cells per request".into());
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

/// Both dense clocks and sparse assignment use exactly the same network
/// snapshot, time budget, event eligibility and projection checks.
pub(crate) struct Prepared<'a> {
    pub(crate) network: crate::calendar::View<'a>,
    pub(crate) windows: Vec<JourneyWindow>,
    pub(crate) origins: Vec<Option<Point>>,
    pub(crate) destinations: Vec<Option<Point>>,
    pub(crate) params: viafold_kernel::TripOptionsParams,
}

impl JourneyMatrixRequest {
    pub(crate) fn prepare<'a>(
        &self,
        engine: &'a Engine,
        cancel: &CancelToken,
    ) -> Result<Prepared<'a>, String> {
        let q = self;
        q.mode.check(&q.limits)?;
        q.policy.check_walk(&engine.network, q.mode)?;
        let windows = q.windows()?;
        let through = windows
            .iter()
            .map(|w| w.deadline_s)
            .max()
            .unwrap_or_default();
        let network = engine.view(q.mode, q.date, &q.limits, through as u32)?;
        let (mut params, _) = search::parameters(&q.reference(), q.allow_estimates, 1)?;
        params.routes = network.routes.clone();
        params.n_threads = q.limits.threads;
        params.cancel = cancel.clone();
        let points = |positions: &[Coordinate]| -> Result<Vec<Option<Point>>, String> {
            let v = positions
                .iter()
                .map(location)
                .collect::<Result<Vec<_>, _>>()?;
            let snaps = engine.projections(&v, q.mode)?;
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
        Ok(Prepared {
            network,
            windows,
            origins,
            destinations,
            params,
        })
    }
}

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
        self.visit_journey_rows(
            q,
            cancel,
            JourneyCell::Unreachable,
            |p, from, to| journey_times(&p.network, from, to, &p.windows, &p.params),
            |origin, sample, cells| {
                emit(JourneyRow {
                    origin,
                    sample,
                    at_s: q.at_s[sample],
                    arrive_by: q.arrive_by,
                    cells,
                })
            },
        )
    }

    /// Like [journey_matrix](Self::journey_matrix), with only elapsed
    /// seconds and status. Retain the selected trip's estimate flag and
    /// distinguish strict misses from unreachable pairs. Each duration
    /// excludes unused time after actual arrival at a deadline.
    pub fn journey_durations(
        &self,
        q: &JourneyMatrixRequest,
        emit: impl FnMut(DurationRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.journey_durations_with_cancel(q, &CancelToken::new(), emit)
    }

    /// As [journey_durations](Self::journey_durations), with cooperative
    /// cancellation. Discard partial output on any search or sink error.
    pub fn journey_durations_with_cancel(
        &self,
        q: &JourneyMatrixRequest,
        cancel: &CancelToken,
        mut emit: impl FnMut(DurationRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.visit_journey_rows(
            q,
            cancel,
            JourneyDuration::Unreachable,
            |p, from, to| journey_durations(&p.network, from, to, &p.windows, &p.params),
            |origin, sample, cells| {
                emit(DurationRow {
                    origin,
                    sample,
                    at_s: q.at_s[sample],
                    arrive_by: q.arrive_by,
                    cells,
                })
            },
        )
    }

    // Keep projection, chunking, search order and scattering identical.
    // The kernel captures the requested payload before allocating result rows.
    fn visit_journey_rows<C: Copy, T: Copy + Into<C>>(
        &self,
        q: &JourneyMatrixRequest,
        cancel: &CancelToken,
        missing: C,
        query: impl Fn(
            &Prepared<'_>,
            &[Point],
            &[Point],
        ) -> Result<Vec<Vec<T>>, viafold_kernel::RouteError>,
        mut emit: impl FnMut(usize, usize, &[C]) -> Result<(), String>,
    ) -> Result<(), String> {
        crate::checkpoint(cancel)?;
        let width = q.dimensions()?;
        let prepared = q.prepare(self, cancel)?;
        let targets: Vec<_> = prepared
            .destinations
            .iter()
            .enumerate()
            .filter_map(|(j, &point)| point.map(|p| (j, p)))
            .collect();
        // Keep only one output row. Unprojectable columns stay missing.
        let mut cells = vec![missing; prepared.destinations.len()];
        let chunk_size = q.cell_budget / width;
        for (block, chunk) in prepared.origins.chunks(chunk_size).enumerate() {
            crate::checkpoint(cancel)?;
            let sources: Vec<_> = chunk.iter().copied().flatten().collect();
            let pairs = sources.len() * targets.len();
            let answers = if pairs == 0 {
                Vec::new()
            } else {
                // A contiguous destination run reuses bounds and predictions.
                // Drop both coordinate buffers before emitting any rows.
                let mut from = Vec::with_capacity(pairs);
                let mut to = Vec::with_capacity(pairs);
                for &(_, point) in &targets {
                    from.extend_from_slice(&sources);
                    to.resize(from.len(), point);
                }
                query(&prepared, &from, &to).map_err(|e| e.to_string())?
            };
            let mut source = 0;
            for (i, point) in chunk.iter().enumerate() {
                let origin = block * chunk_size + i;
                if point.is_none() {
                    cells.fill(missing);
                }
                for (sample, _) in q.at_s.iter().enumerate() {
                    crate::checkpoint(cancel)?;
                    if point.is_some() {
                        for (column, &(j, _)) in targets.iter().enumerate() {
                            let pair = column * sources.len() + source;
                            cells[j] = answers[pair][sample].into();
                        }
                    }
                    emit(origin, sample, &cells)?;
                }
                source += usize::from(point.is_some());
            }
        }
        crate::checkpoint(cancel)
    }
}
